//! 연결된 아이팟 나노 6세대를 USB 장치 목록에서 찾는다. 관리자 권한이 필요 없다.
//!
//! 서명에 쓰는 기기 ID(FireWire GUID)는 드라이브 속성에는 없고 USB 일련번호로만 보인다.
//! 디스크 인터페이스 경로에 그 일련번호가 들어 있으므로, 경로와 드라이브 문자를
//! 디스크 번호로 이어 붙인다.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetLogicalDrives, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER,
};

use crate::DeviceId;

/// 아이팟 나노 6세대의 USB 제조사·제품 ID.
const NANO_6G_HARDWARE_ID: &str = "VID_05AC&PID_1266";
const IPOD_DISK_PREFIX: &str = r"\\?\usbstor#disk&ven_apple&prod_ipod";

pub(crate) struct FoundDevice {
    pub drive: char,
    pub id: DeviceId,
}

pub(crate) fn find_nano_6g() -> io::Result<Vec<FoundDevice>> {
    let drives: Vec<(char, u32)> = drive_letters()
        .filter_map(|drive| Some((drive, disk_number(&format!(r"\\.\{drive}:")).ok()?)))
        .collect();

    let mut found = Vec::new();
    for path in disk_interface_paths()? {
        let Some((serial, id)) = parse_ipod_path(&path) else {
            continue;
        };
        if !is_nano_6g(&serial) {
            continue;
        }
        let disk = disk_number(&path)?;
        let matching = drives.iter().filter(|(_, number)| *number == disk);
        found.extend(matching.map(|&(drive, _)| FoundDevice { drive, id }));
    }
    Ok(found)
}

/// `\\?\usbstor#disk&ven_apple&prod_ipod&rev_1.70#<일련번호>&0#{...}`에서 일련번호를 꺼낸다.
fn parse_ipod_path(path: &str) -> Option<(String, DeviceId)> {
    let path = path.to_ascii_lowercase();
    if !path.starts_with(IPOD_DISK_PREFIX) {
        return None;
    }
    let serial = path.split('#').nth(2)?.split('&').next()?;
    if serial.len() != 16 {
        return None;
    }
    let id = u64::from_str_radix(serial, 16).ok()?;
    Some((serial.to_ascii_uppercase(), id.to_be_bytes()))
}

fn is_nano_6g(serial: &str) -> bool {
    let instance = wide(&format!(r"USB\{NANO_6G_HARDWARE_ID}\{serial}"));
    let mut node = 0;
    let result =
        unsafe { CM_Locate_DevNodeW(&mut node, instance.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    result == CR_SUCCESS
}

fn drive_letters() -> impl Iterator<Item = char> {
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(move |(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| letter)
}

fn disk_interface_paths() -> io::Result<Vec<String>> {
    let failed = |code: u32| io::Error::other(format!("장치 목록 조회 실패(CONFIGRET {code})"));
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

/// 볼륨이나 디스크 경로가 몇 번 물리 디스크에 있는지 알아낸다.
fn disk_number(path: &str) -> io::Result<u32> {
    let path = wide(path);
    // 접근 권한 0: 장치 속성만 조회하고 내용은 읽거나 쓰지 못한다.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            0,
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
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };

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

    #[test]
    fn parses_serial_from_ipod_path() {
        let path = r"\\?\USBSTOR#Disk&Ven_Apple&Prod_iPod&Rev_1.70#000A270012345678&0#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}";
        let (serial, id) = parse_ipod_path(path).unwrap();
        assert_eq!(serial, "000A270012345678");
        assert_eq!(id, [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x78]);
    }

    #[test]
    fn ignores_other_disks() {
        for path in [
            r"\\?\scsi#disk&ven_nvme&prod_wd#5&1&0&000000#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}",
            r"\\?\usbstor#disk&ven_apple&prod_ipod&rev_1.70#short&0#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}",
        ] {
            assert!(parse_ipod_path(path).is_none());
        }
    }
}
