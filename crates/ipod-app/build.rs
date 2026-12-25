//! 아이콘과 버전 정보를 exe에 넣는다.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../assets/icon.ico")
        .set_language(0x0412)
        .set("ProductName", "MyOldIpod")
        .set("FileDescription", "MyOldIpod")
        .set("OriginalFilename", "MyOldIpod.exe");
    resource.compile().expect("리소스를 만들지 못했습니다");
}
