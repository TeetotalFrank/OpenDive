//! 系统授权检查与引导跳转。
//!
//! Windows 的截屏和键鼠控制不需要逐项授权，只有麦克风受“隐私设置”开关控制。

use crate::platform::win32;
use std::ptr;

const MIC_CONSENT_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
const MIC_SETTINGS_URI: &str = "ms-settings:privacy-microphone";

/// 麦克风是否被系统隐私设置禁止。查不到开关（旧版系统）时视为允许。
pub fn microphone_blocked() -> bool {
    let desktop_apps = format!(r"{}\NonPackaged", MIC_CONSENT_KEY);
    any_denied(&[
        // 整台设备的开关
        read_consent(win32::HKEY_LOCAL_MACHINE, MIC_CONSENT_KEY),
        // 当前用户的总开关
        read_consent(win32::HKEY_CURRENT_USER, MIC_CONSENT_KEY),
        // “允许桌面应用访问麦克风”
        read_consent(win32::HKEY_CURRENT_USER, &desktop_apps),
    ])
}

fn any_denied(values: &[Option<String>]) -> bool {
    values
        .iter()
        .flatten()
        .any(|v| v.eq_ignore_ascii_case("deny"))
}

fn read_consent(root: win32::HKEY, subkey: &str) -> Option<String> {
    let (subkey, name) = (win32::wide(subkey), win32::wide("Value"));
    let mut buf = [0u16; 32];
    let mut size = std::mem::size_of_val(&buf) as win32::DWORD;
    let mut kind: win32::DWORD = 0;
    let mut hkey: win32::HKEY = ptr::null_mut();
    let status = unsafe {
        if win32::RegOpenKeyExW(root, subkey.as_ptr(), 0, win32::KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let status = win32::RegQueryValueExW(
            hkey,
            name.as_ptr(),
            ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut size,
        );
        win32::RegCloseKey(hkey);
        status
    };
    if status != 0 || kind != win32::REG_SZ {
        return None;
    }
    let len = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// 打开系统的麦克风隐私设置页。
pub fn open_microphone_settings() -> Result<(), String> {
    shell_open(MIC_SETTINGS_URI)
}

/// 用默认浏览器打开网页；只接受 http(s) 地址，避免误执行本地程序。
pub fn open_web_page(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("not a web address: {}", url));
    }
    shell_open(url)
}

fn shell_open(target: &str) -> Result<(), String> {
    let (verb, file) = (win32::wide("open"), win32::wide(target));
    let code = unsafe {
        win32::ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            win32::SW_SHOW,
        )
    };
    // 返回值大于 32 表示成功，否则是错误码
    if code > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed ({})", code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_switch_turned_off_blocks_the_microphone() {
        let v = |s: &str| Some(s.to_string());
        assert!(!any_denied(&[None, None, None]));
        assert!(!any_denied(&[v("Allow"), v("Allow"), None]));
        assert!(any_denied(&[v("Deny"), v("Allow"), v("Allow")]));
        assert!(any_denied(&[v("Allow"), v("Allow"), v("Deny")]));
    }

    #[test]
    fn registry_strings_are_read() {
        let key = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager";
        assert_eq!(read_consent(win32::HKEY_LOCAL_MACHINE, key), None);
        // 有这个开关的系统上，值只会是 Allow 或 Deny
        if let Some(v) = read_consent(win32::HKEY_CURRENT_USER, MIC_CONSENT_KEY) {
            assert!(matches!(v.as_str(), "Allow" | "Deny" | "Prompt"), "{v}");
        }
    }

    #[test]
    fn missing_registry_key_is_not_a_denial() {
        let missing = format!(r"{}\__openmohangdive_missing__", MIC_CONSENT_KEY);
        assert_eq!(read_consent(win32::HKEY_CURRENT_USER, &missing), None);
    }

    #[test]
    fn only_web_addresses_are_opened() {
        for bad in ["", "calc.exe", "file:///C:/x.exe", "ms-settings:privacy"] {
            assert!(open_web_page(bad).is_err(), "{bad}");
        }
    }
}
