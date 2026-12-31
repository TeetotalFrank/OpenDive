//! 把程序图标、版本信息和 Common Controls v6 声明写入 Windows 可执行文件。

const ICON: &str = "assets/logo/openmohangdive.ico";

/// 没有这份声明时，系统会忽略输入框的灰字提示（`EM_SETCUEBANNER`）。
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

fn main() {
    for path in ["build.rs", "Cargo.toml", ICON] {
        println!("cargo:rerun-if-changed={path}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    // 图标编号与 `win32::APP_ICON_ID` 一致
    res.set_icon_with_id(ICON, "1")
        .set_manifest(MANIFEST)
        .set("ProductName", "OpenMohangDive")
        .set("FileDescription", "OpenMohangDive");
    if let Err(e) = res.compile() {
        panic!("写入程序图标和清单失败，请确认已安装 Windows SDK（rc.exe）：{e}");
    }
}
