#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

const APP_VERSION: &str = "1.1.1";
const PAYLOAD_ZIP: &[u8] = include_bytes!("../payload.zip");
const PAYLOAD_SHA256: &str = include_str!("../payload.sha256");
const EULA_TEXT: &str = include_str!("../../../../EULA.txt");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemColors {
    accent: String,
    accent_light: String,
    accent_dark: String,
    is_dark: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupContext {
    version: String,
    mode: String, // "install" | "uninstall"
    default_dir: String,
    colors: SystemColors,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallOptions {
    install_dir: String,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    auto_start: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UninstallOptions {
    install_dir: String,
    remove_user_data: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    percent: u8,
    step: String,
}

fn to_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

#[cfg(target_os = "windows")]
fn read_system_colors() -> SystemColors {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    if let Ok(settings) = UISettings::new() {
        if let Ok(accent) = settings.GetColorValue(UIColorType::Accent) {
            let light = settings
                .GetColorValue(UIColorType::AccentLight2)
                .unwrap_or(accent);
            let dark = settings
                .GetColorValue(UIColorType::AccentDark1)
                .unwrap_or(accent);
            let bg = settings.GetColorValue(UIColorType::Background).ok();
            let is_dark = bg.map(|c| c.R < 128).unwrap_or(false);
            return SystemColors {
                accent: to_hex(accent.R, accent.G, accent.B),
                accent_light: to_hex(light.R, light.G, light.B),
                accent_dark: to_hex(dark.R, dark.G, dark.B),
                is_dark,
            };
        }
    }
    SystemColors {
        accent: "#3B5BDB".into(),
        accent_light: "#748FFC".into(),
        accent_dark: "#2B44B8".into(),
        is_dark: false,
    }
}

#[cfg(not(target_os = "windows"))]
fn read_system_colors() -> SystemColors {
    SystemColors {
        accent: "#3B5BDB".into(),
        accent_light: "#748FFC".into(),
        accent_dark: "#2B44B8".into(),
        is_dark: false,
    }
}

fn run_hidden_powershell(script: &str) -> Result<(), String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !stderr.is_empty() {
            return Err(stderr);
        }
        if !stdout.is_empty() {
            return Err(stdout);
        }
        return Err(format!("脚本执行异常（退出码 {:?}）", output.status.code()));
    }
    Ok(())
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn stop_running_halolite() {
    let _ = run_hidden_powershell(
        "Get-Process -Name 'HaloLite','HaloLite.Host' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue",
    );
}

#[cfg(target_os = "windows")]
fn read_reg_sz(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_SZ, REG_VALUE_TYPE,
    };

    let mut subkey_w: Vec<u16> = subkey.encode_utf16().collect();
    subkey_w.push(0);
    let mut val_w: Vec<u16> = value_name.encode_utf16().collect();
    val_w.push(0);

    let mut hkey = HKEY::default();
    let status =
        unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey) };
    if status.is_err() {
        return None;
    }

    let mut reg_type = REG_VALUE_TYPE(0);
    let mut size: u32 = 0;
    let q1 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val_w.as_ptr()),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    };
    if q1.is_err() || size == 0 || reg_type != REG_SZ {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }

    let mut buf = vec![0u8; size as usize];
    let q2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val_w.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if q2.is_err() {
        return None;
    }

    let wide: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&ch| ch != 0)
        .collect();
    let s = String::from_utf16_lossy(&wide)
        .trim()
        .trim_end_matches('\\')
        .to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(target_os = "windows")]
fn is_webview2_installed() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    const SUBKEYS: &[(windows::Win32::System::Registry::HKEY, &str)] = &[
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ),
    ];

    for (root, subkey) in SUBKEYS {
        if let Some(pv) = read_reg_sz(*root, subkey, "pv") {
            if pv != "0.0.0.0" {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn show_native_msgbox(
    title: &str,
    text: &str,
    flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) -> windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::MessageBoxW;

    let mut t_w: Vec<u16> = title.encode_utf16().collect();
    t_w.push(0);
    let mut b_w: Vec<u16> = text.encode_utf16().collect();
    b_w.push(0);
    unsafe { MessageBoxW(None, PCWSTR(b_w.as_ptr()), PCWSTR(t_w.as_ptr()), flags) }
}

#[cfg(target_os = "windows")]
fn ensure_webview2_runtime() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_YESNO,
    };

    if is_webview2_installed() {
        return true;
    }

    let answer = show_native_msgbox(
        "HaloLite 安装程序",
        "当前系统缺少 Microsoft Edge WebView2 运行时，安装界面需要该组件。\n\n是否立即自动下载并安装微软官方 WebView2 运行时？",
        MB_YESNO | MB_ICONINFORMATION,
    );
    if answer != IDYES {
        return false;
    }

    let install_script = r#"
        $ErrorActionPreference = 'Stop'
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $dst = Join-Path $env:TEMP 'MicrosoftEdgeWebview2Setup.exe'
        Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $dst -UseBasicParsing
        $p = Start-Process -FilePath $dst -ArgumentList '/silent','/install' -Wait -PassThru
        Remove-Item $dst -Force -ErrorAction SilentlyContinue
        if ($p.ExitCode -ne 0) { exit $p.ExitCode }
    "#;

    if let Err(err) = run_hidden_powershell(install_script) {
        show_native_msgbox(
            "HaloLite 安装程序",
            &format!(
                "自动安装 WebView2 运行时失败：{err}\n\n请手动访问微软官网下载安装 Evergreen WebView2 Runtime 后重新运行本安装程序。"
            ),
            MB_OK | MB_ICONERROR,
        );
        return false;
    }

    if !is_webview2_installed() {
        show_native_msgbox(
            "HaloLite 安装程序",
            "未检测到已安装的 WebView2 运行时，请手动安装 Microsoft Edge WebView2 Runtime 后重试。",
            MB_OK | MB_ICONERROR,
        );
        return false;
    }
    true
}

fn default_install_dir() -> String {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        // 优先沿用本安装器已记录路径，也兼容旧版 Inno Setup 的安装路径
        const KEYS: &[&str] = &[
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\HaloLite",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{7A9B2F40-6C8E-4E91-9D33-3F5D2B1A8E10}_is1",
        ];
        for key in KEYS {
            for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
                if let Some(existing) = read_reg_sz(root, key, "InstallLocation") {
                    if !existing.is_empty() {
                        return existing;
                    }
                }
            }
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        return PathBuf::from(pf)
            .join("HaloLite")
            .to_string_lossy()
            .to_string();
    }
    r"C:\Program Files\HaloLite".to_string()
}

fn is_uninstall_mode() -> bool {
    std::env::args().any(|a| {
        a.eq_ignore_ascii_case("--uninstall") || a.eq_ignore_ascii_case("/uninstall")
    })
}

fn detect_installed_dir() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("HaloLite.exe").exists() {
                return dir.to_string_lossy().to_string();
            }
        }
    }
    default_install_dir()
}

#[tauri::command]
fn get_setup_context() -> SetupContext {
    let uninstall = is_uninstall_mode();
    SetupContext {
        version: APP_VERSION.to_string(),
        mode: if uninstall { "uninstall" } else { "install" }.to_string(),
        default_dir: if uninstall {
            detect_installed_dir()
        } else {
            default_install_dir()
        },
        colors: read_system_colors(),
    }
}

#[tauri::command]
fn get_eula_text() -> String {
    EULA_TEXT.trim_start_matches('\u{FEFF}').to_string()
}

#[tauri::command]
async fn browse_install_dir(app: AppHandle) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_title("选择 HaloLite 安装文件夹")
        .pick_folder(move |folder| {
            let _ = tx.send(folder.map(|p| p.to_string()));
        });
    rx.recv().ok().flatten().map(|base| {
        let p = PathBuf::from(&base);
        if p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("HaloLite"))
            .unwrap_or(false)
        {
            base
        } else {
            p.join("HaloLite").to_string_lossy().to_string()
        }
    })
}

fn emit_progress(app: &AppHandle, percent: u8, step: &str) {
    let _ = app.emit(
        "setup-progress",
        ProgressEvent {
            percent,
            step: step.to_string(),
        },
    );
}

#[tauri::command]
async fn run_install(app: AppHandle, options: InstallOptions) -> Result<String, String> {
    let handle = app.clone();
    std::thread::spawn(move || -> Result<String, String> {
        let target_dir = PathBuf::from(options.install_dir.trim());
        if target_dir.as_os_str().is_empty() {
            return Err("安装路径不能为空".into());
        }

        emit_progress(&handle, 5, "正在校验安装包完整性…");
        {
            use sha2::{Digest, Sha256};
            let actual = hex::encode(Sha256::digest(PAYLOAD_ZIP));
            let expected = PAYLOAD_SHA256.trim().to_ascii_lowercase();
            if expected.len() == 64 && actual != expected {
                return Err("安装包数据校验失败 (SHA256 不匹配)，请重新下载官方安装包".into());
            }
        }

        emit_progress(&handle, 10, "正在停止旧版后台与界面进程…");
        stop_running_halolite();
        std::thread::sleep(std::time::Duration::from_millis(300));

        fs::create_dir_all(&target_dir).map_err(|e| format!("无法创建安装目录: {e}"))?;

        emit_progress(&handle, 14, "正在解压程序文件与运行时…");
        let reader = Cursor::new(PAYLOAD_ZIP);
        let mut archive =
            zip::ZipArchive::new(reader).map_err(|e| format!("安装包数据损坏: {e}"))?;
        let total = archive.len().max(1);
        let mut total_bytes: u64 = 0;

        for i in 0..total {
            let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel_path) = file.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let out_path = target_dir.join(rel_path);
            if file.is_dir() {
                fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            } else {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let mut out_file = fs::File::create(&out_path)
                    .map_err(|e| format!("写入文件失败 ({}): {e}", out_path.display()))?;
                let mut buf = [0u8; 32768];
                loop {
                    let n = file.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    out_file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    total_bytes += n as u64;
                }
            }

            if i % 8 == 0 || i + 1 == total {
                let pct = 14 + ((i + 1) * 70 / total) as u8;
                emit_progress(&handle, pct.min(84), "正在释放程序文件…");
            }
        }

        emit_progress(&handle, 88, "正在配置卸载程序…");
        let uninstall_exe = target_dir.join("Uninstall.exe");
        if let Ok(self_exe) = std::env::current_exe() {
            if self_exe != uninstall_exe {
                let _ = fs::copy(&self_exe, &uninstall_exe);
            }
        }
        // 清理旧 Inno Setup 遗留的 unins000 文件
        let _ = fs::remove_file(target_dir.join("unins000.exe"));
        let _ = fs::remove_file(target_dir.join("unins000.dat"));

        let app_exe = target_dir.join("HaloLite.exe");
        let host_exe = target_dir.join("HaloLite.Host.exe");
        let ico_path = target_dir.join("HaloLite.ico");

        let exe_str = ps_escape(&app_exe.to_string_lossy());
        let host_str = ps_escape(&host_exe.to_string_lossy());
        let dir_str = ps_escape(&target_dir.to_string_lossy());
        let ico_str = ps_escape(&ico_path.to_string_lossy());
        let uninst_str = ps_escape(&uninstall_exe.to_string_lossy());

        emit_progress(&handle, 93, "正在创建快捷方式与系统注册信息…");
        let mut ps_lines = vec!["$ws = New-Object -ComObject WScript.Shell".to_string()];

        if options.desktop_shortcut {
            ps_lines.push(format!(
                "$d = [Environment]::GetFolderPath('Desktop'); \
                 $s = $ws.CreateShortcut((Join-Path $d 'HaloLite.lnk')); \
                 $s.TargetPath = '{exe_str}'; \
                 $s.WorkingDirectory = '{dir_str}'; \
                 $s.IconLocation = '{ico_str},0'; \
                 $s.Description = 'HaloLite - 花再 Halo 轻量控制器'; \
                 $s.Save()"
            ));
        }

        if options.start_menu_shortcut {
            ps_lines.push(format!(
                "$sm = [Environment]::GetFolderPath('CommonPrograms'); \
                 $s2 = $ws.CreateShortcut((Join-Path $sm 'HaloLite.lnk')); \
                 $s2.TargetPath = '{exe_str}'; \
                 $s2.WorkingDirectory = '{dir_str}'; \
                 $s2.IconLocation = '{ico_str},0'; \
                 $s2.Description = 'HaloLite - 花再 Halo 轻量控制器'; \
                 $s2.Save()"
            ));
        }

        if options.auto_start {
            ps_lines.push(format!(
                "New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Force | Out-Null; \
                 Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'HaloLite' -Value '\"{host_str}\"'"
            ));
        } else {
            ps_lines.push(
                "try { Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'HaloLite' -ErrorAction SilentlyContinue } catch {}"
                    .to_string(),
            );
        }

        let est_kb = (total_bytes / 1024).max(4096);
        ps_lines.push(format!(
            "$reg = 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HaloLite'; \
             New-Item -Path $reg -Force | Out-Null; \
             Set-ItemProperty -Path $reg -Name 'DisplayName' -Value 'HaloLite'; \
             Set-ItemProperty -Path $reg -Name 'DisplayVersion' -Value '{APP_VERSION}'; \
             Set-ItemProperty -Path $reg -Name 'Publisher' -Value 'wzyzy0v0'; \
             Set-ItemProperty -Path $reg -Name 'URLInfoAbout' -Value 'https://github.com/wzyzy0v0/HaloLite'; \
             Set-ItemProperty -Path $reg -Name 'InstallLocation' -Value '{dir_str}'; \
             Set-ItemProperty -Path $reg -Name 'DisplayIcon' -Value '{ico_str}'; \
             Set-ItemProperty -Path $reg -Name 'UninstallString' -Value '\"{uninst_str}\" --uninstall'; \
             Set-ItemProperty -Path $reg -Name 'NoModify' -Type DWord -Value 1; \
             Set-ItemProperty -Path $reg -Name 'NoRepair' -Type DWord -Value 1; \
             Set-ItemProperty -Path $reg -Name 'EstimatedSize' -Type DWord -Value {est_kb}; \
             foreach ($old in @( \
               'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HaloLite', \
               'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{7A9B2F40-6C8E-4E91-9D33-3F5D2B1A8E10}}_is1', \
               'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{7A9B2F40-6C8E-4E91-9D33-3F5D2B1A8E10}}_is1' \
             )) {{ if (Test-Path -LiteralPath $old) {{ try {{ Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue }} catch {{}} }} }}; \
             exit 0"
        ));

        run_hidden_powershell(&ps_lines.join("; "))?;

        emit_progress(&handle, 100, "安装完成");
        Ok(app_exe.to_string_lossy().to_string())
    })
    .join()
    .map_err(|_| "安装线程异常退出".to_string())?
}

#[tauri::command]
fn launch_app(app: AppHandle, exe_path: String) -> Result<(), String> {
    let p = PathBuf::from(&exe_path);
    let mut cmd = Command::new(&p);
    if let Some(dir) = p.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().map_err(|e| format!("启动 HaloLite 失败: {e}"))?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn run_uninstall(app: AppHandle, options: UninstallOptions) -> Result<(), String> {
    let handle = app.clone();
    std::thread::spawn(move || -> Result<(), String> {
        let dir = PathBuf::from(options.install_dir.trim());
        emit_progress(&handle, 15, "正在关闭运行中的 HaloLite…");
        stop_running_halolite();
        std::thread::sleep(std::time::Duration::from_millis(300));

        emit_progress(&handle, 45, "正在移除快捷方式、开机自启与卸载注册项…");
        let cleanup_script = "Remove-Item -Path (Join-Path ([Environment]::GetFolderPath('Desktop')) 'HaloLite.lnk') -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path (Join-Path ([Environment]::GetFolderPath('Programs')) 'HaloLite.lnk') -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path (Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'HaloLite.lnk') -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path (Join-Path ([Environment]::GetFolderPath('Programs')) 'HaloLite') -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'HaloLite' -ErrorAction SilentlyContinue; \
             Remove-Item -Path 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HaloLite' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HaloLite' -Recurse -Force -ErrorAction SilentlyContinue";
        let _ = run_hidden_powershell(cleanup_script);

        emit_progress(&handle, 75, "正在清理程序文件…");
        if dir.exists() {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.eq_ignore_ascii_case("Uninstall.exe"))
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    if path.is_dir() {
                        let _ = fs::remove_dir_all(&path);
                    } else {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }

        if options.remove_user_data {
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                let _ = fs::remove_dir_all(PathBuf::from(&local).join("HaloLite"));
            }
        }

        let dir_esc = ps_escape(&dir.to_string_lossy());
        let mut self_del = Command::new("cmd");
        self_del.args([
            "/C",
            &format!("ping 127.0.0.1 -n 3 > nul & rmdir /S /Q \"{}\"", dir_esc),
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            self_del.creation_flags(CREATE_NO_WINDOW);
        }
        let _ = self_del.spawn();

        emit_progress(&handle, 100, "卸载完成");
        Ok(())
    })
    .join()
    .map_err(|_| "卸载线程异常".to_string())?
}

fn main() {
    #[cfg(target_os = "windows")]
    if !ensure_webview2_runtime() {
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let colors = read_system_colors();
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    use window_vibrancy::{apply_acrylic, apply_mica};
                    if apply_mica(&window, Some(colors.is_dark)).is_err() {
                        let tint = if colors.is_dark {
                            (24, 24, 28, 190)
                        } else {
                            (245, 245, 248, 200)
                        };
                        let _ = apply_acrylic(&window, Some(tint));
                    }
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_setup_context,
            get_eula_text,
            browse_install_dir,
            run_install,
            launch_app,
            run_uninstall,
        ])
        .run(tauri::generate_context!())
        .expect("error running HaloLite Setup");
}
