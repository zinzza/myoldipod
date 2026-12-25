//! 연결된 아이팟 나노 6세대를 USB 장치 목록에서 찾는다. 관리자 권한이 필요 없다.
//!
//! 서명에 쓰는 기기 ID(FireWire GUID)는 드라이브 속성에는 없고 USB 일련번호로만 보인다.
//! 디스크 장치에서 부모 장치를 따라 올라가 USB 장치를 찾고, 드라이브 문자와는 디스크 번호로
//! 이어 붙인다. Apple 드라이버가 있으면 디스크와 USB 장치 사이에 장치가 하나 더 있다.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_IDW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
};
use windows_sys::Win32::Devices::Properties::DEVPKEY_Device_InstanceId;
use windows_sys::Win32::Foundation::{
    ERROR_NO_MEDIA_IN_DRIVE, ERROR_NOT_READY, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetLogicalDrives,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_CHECK_VERIFY2,
    IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER,
};

use crate::{DeviceId, trf};

/// 아이팟 나노 6세대의 USB 장치 이름에서 일련번호 앞부분. 제조사·제품 ID가 들어 있다.
const NANO_6G_PREFIX: &str = r"USB\VID_05AC&PID_1266\";

pub(crate) struct FoundDevice {
    pub drive: char,
    pub id: DeviceId,
}

pub(crate) fn find_nano_6g() -> io::Result<Vec<FoundDevice>> {
    let drives: Vec<(char, u32)> = drive_letters()
        .filter_map(|drive| Some((drive, disk_number(&volume_path(drive)).ok()?)))
        .collect();

    let mut found = Vec::new();
    for path in disk_interface_paths()? {
        let Some(id) = ancestors(&path).find_map(|name| nano_6g_id(&name)) else {
            continue;
        };
        let disk = disk_number(&path)?;
        let matching = drives
            .iter()
            .filter(|(drive, number)| *number == disk && has_media(*drive));
        found.extend(matching.map(|&(drive, _)| FoundDevice { drive, id }));
    }
    Ok(found)
}

/// 드라이브를 안전하게 꺼낸다. 다른 프로그램이 파일을 열어 두었으면 `ResourceBusy`로 실패한다.
pub(crate) fn eject(drive: char) -> io::Result<()> {
    const TRIES: u32 = 20;
    const WAIT: Duration = Duration::from_millis(200);
    let volume = open(&volume_path(drive), GENERIC_READ | GENERIC_WRITE)?;
    // 백신이나 탐색기가 잠깐 여는 일이 잦아 몇 번 더 해 본다. 억지로 떼어 내지는 않는다.
    let mut tries = 1;
    while control(&volume, FSCTL_LOCK_VOLUME).is_err() {
        if tries == TRIES {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        tries += 1;
        thread::sleep(WAIT);
    }
    control(&volume, FSCTL_DISMOUNT_VOLUME)?;
    control(&volume, IOCTL_STORAGE_EJECT_MEDIA)
}

/// 꺼낸 아이팟은 케이블이 꽂혀 있는 동안 내용이 없는 드라이브로 남는다.
fn has_media(drive: char) -> bool {
    let checked = open(&volume_path(drive), FILE_READ_ATTRIBUTES)
        .and_then(|volume| control(&volume, IOCTL_STORAGE_CHECK_VERIFY2));
    let is_empty = |error: io::Error| {
        let empty = [ERROR_NOT_READY, ERROR_NO_MEDIA_IN_DRIVE].map(|code| Some(code as i32));
        empty.contains(&error.raw_os_error())
    };
    !checked.is_err_and(is_empty)
}

/// 나노 6세대의 USB 장치 이름이면 그 일련번호를 기기 ID로 바꾼다.
fn nano_6g_id(instance: &str) -> Option<DeviceId> {
    let (prefix, serial) = instance.split_at_checked(NANO_6G_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(NANO_6G_PREFIX) || serial.len() != 16 {
        return None;
    }
    let id = u64::from_str_radix(serial, 16).ok()?;
    Some(id.to_be_bytes())
}

/// 디스크 장치부터 부모를 따라 올라가며 만나는 장치들의 이름.
fn ancestors(disk_interface: &str) -> impl Iterator<Item = String> {
    let parent = |node: &u32| {
        let mut parent = 0;
        let result = unsafe { CM_Get_Parent(&mut parent, *node, 0) };
        (result == CR_SUCCESS).then_some(parent)
    };
    std::iter::successors(device_node(disk_interface), parent).filter_map(instance_name)
}

fn device_node(interface: &str) -> Option<u32> {
    let interface = wide(interface);
    let mut name = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
    let mut size = size_of_val(&name) as u32;
    let mut kind = 0;
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            interface.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            name.as_mut_ptr().cast(),
            &mut size,
            0,
        )
    };
    if result != CR_SUCCESS {
        return None;
    }
    let mut node = 0;
    let result = unsafe { CM_Locate_DevNodeW(&mut node, name.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    (result == CR_SUCCESS).then_some(node)
}

fn instance_name(node: u32) -> Option<String> {
    let mut name = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
    let result = unsafe { CM_Get_Device_IDW(node, name.as_mut_ptr(), name.len() as u32, 0) };
    if result != CR_SUCCESS {
        return None;
    }
    let length = name.iter().position(|&unit| unit == 0)?;
    Some(String::from_utf16_lossy(&name[..length]))
}

fn drive_letters() -> impl Iterator<Item = char> {
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(move |(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| letter)
}

fn disk_interface_paths() -> io::Result<Vec<String>> {
    let failed = |code: u32| {
        io::Error::other(trf!(
            "listing devices failed (CONFIGRET {code})",
            "장치 목록 조회 실패(CONFIGRET {code})"
        ))
    };
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut length = 0;
    let result = unsafe {
        CM_Get_Device_Interface_List_SizeW(&mut length, &GUID_DEVINTERFACE_DISK, ptr::null(), flags)
    };
    if result != CR_SUCCESS {
        return Err(failed(result));
    }
    let mut buffer = vec![0u16; length as usize];
    let result = unsafe {
        CM_Get_Device_Interface_ListW(
            &GUID_DEVINTERFACE_DISK,
            ptr::null(),
            buffer.as_mut_ptr(),
            length,
            flags,
        )
    };
    if result != CR_SUCCESS {
        return Err(failed(result));
    }
    Ok(buffer
        .split(|&unit| unit == 0)
        .filter(|path| !path.is_empty())
        .map(String::from_utf16_lossy)
        .collect())
}

fn volume_path(drive: char) -> String {
    format!(r"\\.\{drive}:")
}

fn open(path: &str, access: u32) -> io::Result<OwnedHandle> {
    let path = wide(path);
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// 주고받을 자료가 없는 명령을 볼륨에 보낸다.
fn control(volume: &OwnedHandle, code: u32) -> io::Result<()> {
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            code,
            ptr::null(),
            0,
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        )
    };
    match ok {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// 볼륨이나 디스크 경로가 몇 번 물리 디스크에 있는지 알아낸다.
fn disk_number(path: &str) -> io::Result<u32> {
    // 접근 권한 0: 장치 속성만 조회하고 내용은 읽거나 쓰지 못한다.
    let handle = open(path, 0)?;
    let mut number = STORAGE_DEVICE_NUMBER::default();
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            ptr::null(),
            0,
            (&raw mut number).cast(),
            size_of_val(&number) as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(number.DeviceNumber)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x78];

    fn find(chain: &[&str]) -> Option<DeviceId> {
        chain.iter().find_map(|name| nano_6g_id(name))
    }

    #[test]
    fn finds_the_serial_above_the_disk() {
        let plain = [
            r"USBSTOR\DISK&VEN_APPLE&PROD_IPOD&REV_1.70\000A270012345678&0",
            r"USB\VID_05AC&PID_1266\000A270012345678",
            r"USB\ROOT_HUB30\4&1&0&0",
        ];
        assert_eq!(find(&plain), Some(ID));
        // Apple 드라이버가 설치된 PC
        let composite = [
            r"USBSTOR\DISK&VEN_APPLE&PROD_IPOD&REV_1.70\7&1&0&000A270012345678&0",
            r"USB\VID_05ac&PID_1266&MI_00\6&1&0",
            r"USB\VID_05AC&PID_1266\000A270012345678",
            r"USB\ROOT_HUB30\4&1&0&0",
        ];
        assert_eq!(find(&composite), Some(ID));
    }

    #[test]
    fn ignores_other_devices() {
        let others = [
            r"USB\VID_05AC&PID_1267\000A270012345678",
            r"USB\VID_05AC&PID_1266&MI_00\6&1&0",
            r"USB\VID_05AC&PID_1266\short",
            r"SCSI\DISK&VEN_NVME&PROD_WD\5&1&0&000000",
            "HTREE\\ROOT\\0",
        ];
        assert_eq!(find(&others), None);
    }

    #[test]
    fn sees_the_system_drive_as_ready() {
        assert!(has_media('C'));
    }

    #[test]
    fn walks_up_from_every_disk() {
        for path in disk_interface_paths().unwrap() {
            assert!(ancestors(&path).count() > 1, "부모 장치가 있어야 한다");
        }
    }
}
