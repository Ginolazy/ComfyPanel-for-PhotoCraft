#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use photocraft_core::{DocInspectInfo, ExportResult, PhotocraftClient, PlaceResult};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

static IS_RESTARTING_PHOTOCRAFT: AtomicBool = AtomicBool::new(false);

fn is_control_port_open() -> bool {
    let addr: std::net::SocketAddr = "127.0.0.1:44600".parse().unwrap();
    std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).is_ok()
}

#[cfg(target_os = "macos")]
fn launch_photocraft_with_control(_known_exe: Option<&str>) {
    let bin = "/Applications/PhotoCraft.app/Contents/MacOS/PhotoCraft";
    if std::path::Path::new(bin).exists() {
        let _ = std::process::Command::new(bin)
            .args(["--control", "44600"])
            .spawn();
    }
}

#[cfg(target_os = "windows")]
fn find_running_photocraft_exe() -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let self_pid = std::process::id();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == 0 || snapshot == -1isize {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut result = None;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID != self_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                    if name.contains("photocraft") && !name.contains("comfypanel") {
                        let handle =
                            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                        if handle != 0 {
                            let mut buf = [0u16; 1024];
                            let mut size = buf.len() as u32;
                            let ok =
                                QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
                            CloseHandle(handle);
                            if ok != 0 && size > 0 {
                                result = Some(String::from_utf16_lossy(&buf[..size as usize]));
                                break;
                            }
                        }
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        result
    }
}

#[cfg(target_os = "windows")]
fn detect_photocraft_exe_windows() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let ps_cmd = r#"$paths = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'); Get-ItemProperty $paths -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like '*PhotoCraft*' } | ForEach-Object { if ($_.InstallLocation) { Join-Path $_.InstallLocation 'PhotoCraft.exe' } elseif ($_.DisplayIcon) { ($_.DisplayIcon -split ',')[0].Trim('"') } } | Where-Object { Test-Path $_ } | Select-Object -First 1"#;
    if let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() && std::path::Path::new(&p).exists() {
                return Some(p);
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn launch_photocraft_with_control(known_exe: Option<&str>) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let exe_path = known_exe
        .map(|s| s.to_string())
        .or_else(detect_photocraft_exe_windows);

    if let Some(path) = exe_path {
        if std::path::Path::new(&path).exists() {
            let _ = std::process::Command::new(&path)
                .args(["--control", "44600"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
}

#[cfg(target_os = "macos")]
fn ask_restart_photocraft() -> bool {
    let script = r#"display dialog "检测到 PhotoCraft 已启动，但未开启控制端口（44600），ComfyPanel 无法取图。\n是否重启 PhotoCraft 以建立连接？" with title "ComfyPanel" buttons {"取消", "重启 PhotoCraft"} default button "重启 PhotoCraft" with icon caution"#;
    std::process::Command::new("osascript")
        .args(["-e", script])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn ask_restart_photocraft() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    };
    let text: Vec<u16> = "检测到 PhotoCraft 已启动，但未开启控制端口（44600），ComfyPanel 无法取图。\n是否重启 PhotoCraft 以建立连接？\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "ComfyPanel\0".encode_utf16().collect();
    let res = unsafe {
        MessageBoxW(
            0,
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
        )
    };
    res == IDYES
}

#[cfg(target_os = "macos")]
fn quit_photocraft_gracefully() {
    let _ = std::process::Command::new("osascript")
        .args(["-e", r#"tell application "PhotoCraft" to quit"#])
        .output();
}

#[cfg(target_os = "windows")]
fn quit_photocraft_gracefully() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new("taskkill")
        .args(["/IM", "PhotoCraft.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn ensure_photocraft_control_started() {
    std::thread::spawn(|| {
        if is_control_port_open() {
            return;
        }
        #[cfg(target_os = "windows")]
        let running_exe = find_running_photocraft_exe();
        #[cfg(target_os = "macos")]
        let running_exe: Option<String> = None;

        let is_running = running_exe.is_some() || is_photocraft_process_running();
        if !is_running {
            launch_photocraft_with_control(None);
            return;
        }
        if ask_restart_photocraft() {
            IS_RESTARTING_PHOTOCRAFT.store(true, Ordering::SeqCst);
            quit_photocraft_gracefully();
            for _ in 0..75 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if !is_photocraft_process_running() {
                    break;
                }
            }
            if !is_photocraft_process_running() {
                launch_photocraft_with_control(running_exe.as_deref());
                for _ in 0..25 {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if is_photocraft_process_running() {
                        break;
                    }
                }
            }
            IS_RESTARTING_PHOTOCRAFT.store(false, Ordering::SeqCst);
        }
    });
}
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, LogicalPosition, Manager, State, Url, WebviewWindow, WindowEvent,
};

struct AppState {
    client: Arc<PhotocraftClient>,
}

fn make_relay_init_script() -> &'static str {
    r#"(function() {
    var host = window.location.host;
    if (!host) return;
    if (window._tauriRelayHost === host) return;
    window._tauriRelayHost = host;

    var proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    var RELAY_URL = proto + '//' + host + '/comfypanel/ws/ext_bridge?role=embedded';
    var relayWs = null;

    function connectRelay() {
        try {
            relayWs = new WebSocket(RELAY_URL);
            relayWs.onmessage = function(evt) {
                try { window.postMessage(JSON.parse(evt.data), '*'); } catch(e) {}
            };
            relayWs.onclose = function() {
                relayWs = null;
                setTimeout(connectRelay, 3000);
            };
        } catch(e) {
            setTimeout(connectRelay, 5000);
        }
    }
    connectRelay();

    window.uxpHost = {
        postMessage: function(payload) {
            if (relayWs && relayWs.readyState === 1) {
                try { relayWs.send(JSON.stringify(payload)); } catch(e) {}
            }
        }
    };
})();"#
}

#[tauri::command]
async fn bridge_navigate(app: AppHandle, url: String) -> Result<(), String> {
    let parsed_url = Url::parse(&url).map_err(|e| e.to_string())?;

    if let Some(win) = app.get_webview_window("comfy_bridge") {
        win.navigate(parsed_url).map_err(|e| e.to_string())?;
    } else {
        let init_script = make_relay_init_script();
        tauri::WebviewWindowBuilder::new(
            &app,
            "comfy_bridge",
            tauri::WebviewUrl::External(parsed_url),
        )
        .title("ComfyUI - ComfyPanel Companion")
        .inner_size(1280.0, 860.0)
        .center()
        .resizable(true)
        .decorations(true)
        .visible(false)
        .initialization_script(init_script)
        .build()
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn bridge_toggle_view(app: AppHandle, visible: Option<bool>) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("comfy_bridge") {
        let is_visible = win.is_visible().map_err(|e| e.to_string())?;
        let should_show = visible.unwrap_or(!is_visible);
        if should_show {
            win.show().map_err(|e| e.to_string())?;
            win.set_focus().map_err(|e| e.to_string())?;
        } else {
            win.hide().map_err(|e| e.to_string())?;
        }
        Ok(should_show)
    } else {
        Err("comfy_bridge window not found".to_string())
    }
}

#[tauri::command]
async fn bridge_send(app: AppHandle, payload: serde_json::Value) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("comfy_bridge") {
        let script = format!(
            "window.postMessage({}, '*');",
            serde_json::to_string(&payload).map_err(|e| e.to_string())?
        );
        win.eval(&script).map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err("comfy_bridge window not found".to_string())
    }
}

fn resolve_data_file_path(app: &AppHandle, rel_path: &str) -> Result<std::path::PathBuf, String> {
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let path = std::path::Path::new(rel_path);
    if path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_)))
    {
        return Err("Invalid path: parent directory traversal or absolute path is not allowed".to_string());
    }
    Ok(base.join(path))
}

#[tauri::command]
async fn fs_read_data_file(app: AppHandle, rel_path: String) -> Result<String, String> {
    let full = resolve_data_file_path(&app, &rel_path)?;
    std::fs::read_to_string(&full).map_err(|e| format!("read_data_file({rel_path}): {e}"))
}

#[tauri::command]
async fn fs_write_data_file(app: AppHandle, rel_path: String, content: String) -> Result<(), String> {
    let full = resolve_data_file_path(&app, &rel_path)?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir({rel_path}): {e}"))?;
    }
    std::fs::write(&full, content).map_err(|e| format!("write_data_file({rel_path}): {e}"))
}

#[tauri::command]
async fn fs_read_binary_file(path: String) -> Result<Vec<u8>, String> {
    let mut clean = path.trim().to_string();
    if let Some(stripped) = clean.strip_prefix("asset://localhost") {
        clean = stripped.to_string();
    } else if let Some(stripped) = clean.strip_prefix("file://") {
        clean = stripped.to_string();
    }
    if let Ok(parsed) = Url::parse(&format!("file://{}", clean)) {
        if let Ok(file_path) = parsed.to_file_path() {
            return std::fs::read(&file_path).map_err(|e| format!("fs_read_binary_file({:?}): {e}", file_path));
        }
    }
    std::fs::read(&clean).map_err(|e| format!("fs_read_binary_file({clean}): {e}"))
}

#[tauri::command]
async fn photocraft_get_status(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.client.is_running().await)
}

#[tauri::command]
async fn photocraft_get_cache_dir(app: AppHandle) -> Result<String, String> {
    let p = get_safe_temp_dir(&app)?;
    Ok(p.to_string_lossy().replace('\\', "/"))
}

#[tauri::command]
async fn photocraft_get_doc_info(state: State<'_, AppState>) -> Result<DocInspectInfo, String> {
    state.client.inspect_document().await
}

#[tauri::command]
async fn photocraft_export_document(
    state: State<'_, AppState>,
    target_path: String,
    base_mode: Option<String>,
    crop_mode: Option<String>,
    mask_mode: Option<String>,
    output_mode: Option<String>,
) -> Result<ExportResult, String> {
    let t0 = std::time::Instant::now();
    eprintln!("[Tauri] photocraft_export_document START! output_mode: {:?}, base_mode: {:?}", output_mode, base_mode);
    let res = state.client.export_document(&target_path, base_mode, crop_mode, mask_mode, output_mode).await;
    let elapsed = t0.elapsed();
    match &res {
        Ok(r) => eprintln!("[Tauri] export_document SUCCESS in {:.2?}! has_thumb: {}, thumb_len: {}", elapsed, r.thumbnail_b64.is_some(), r.thumbnail_b64.as_ref().map(|s| s.len()).unwrap_or(0)),
        Err(e) => eprintln!("[Tauri] export_document ERROR in {:.2?}: {}", elapsed, e),
    }
    res
}

#[tauri::command]
async fn check_file_exists(path: String) -> bool {
    let clean_path = path.trim_start_matches("file://");
    std::path::Path::new(clean_path).exists()
}

#[tauri::command]
async fn http_proxy(
    url: String,
    method: Option<String>,
    headers: Option<std::collections::HashMap<String, String>>,
    body: Option<serde_json::Value>,
    timeout_ms: Option<u64>,
) -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(timeout_ms.unwrap_or(30000)))
        .build()
        .map_err(|e| e.to_string())?;

    let req_method = reqwest::Method::from_bytes(
        method
            .unwrap_or_else(|| "GET".to_string())
            .to_uppercase()
            .as_bytes(),
    )
    .map_err(|e| e.to_string())?;

    let mut req = client.request(req_method, &url);
    if let Some(hdrs) = headers {
        for (k, v) in hdrs {
            req = req.header(&k, &v);
        }
    }
    if let Some(b) = body {
        if !b.is_null() {
            req = req.json(&b);
        }
    }

    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let ok = resp.status().is_success();
    let text = resp.text().await.unwrap_or_default();
    let data: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| serde_json::Value::String(text));

    Ok(serde_json::json!({
        "ok": ok,
        "status": status,
        "data": data
    }))
}

#[tauri::command]
async fn pick_local_file(
    app: AppHandle,
    extensions: Vec<String>,
    target_folder: Option<String>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "macos")]
    let selected_path = {
        let type_clause = if extensions.is_empty() {
            String::new()
        } else {
            let types_str = extensions
                .iter()
                .map(|ext| format!("\"{}\"", ext))
                .collect::<Vec<_>>()
                .join(", ");
            format!(" of type {{{}}}", types_str)
        };
        let script = format!(
            "POSIX path of (choose file with prompt \"Select File\"{})",
            type_clause
        );
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .map_err(|e| format!("Failed to launch file picker: {}", e))?;
        if output.status.success() {
            let res = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if res.is_empty() {
                return Ok(serde_json::json!({ "success": false, "error": "User cancelled" }));
            }
            res
        } else {
            return Ok(serde_json::json!({ "success": false, "error": "User cancelled" }));
        }
    };

    #[cfg(target_os = "windows")]
    let selected_path = {
        let filter = if extensions.is_empty() {
            "All Files (*.*)|*.*".to_string()
        } else {
            let exts = extensions
                .iter()
                .map(|ext| format!("*.{}", ext))
                .collect::<Vec<_>>()
                .join(";");
            format!("Supported Files ({})|{}|All Files (*.*)|*.*", exts, exts)
        };
        let ps_cmd = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; $f.Filter = '{}'; if ($f.ShowDialog() -eq 'OK') {{ $f.FileName }}",
            filter
        );
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .output()
            .map_err(|e| format!("Failed to launch Windows file picker: {}", e))?;
        if output.status.success() {
            let res = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if res.is_empty() {
                return Ok(serde_json::json!({ "success": false, "error": "User cancelled" }));
            }
            res
        } else {
            return Ok(serde_json::json!({ "success": false, "error": "User cancelled" }));
        }
    };

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let selected_path = return Err("File picker is not supported on this OS".to_string());

    let src_path = std::path::Path::new(&selected_path);
    if !src_path.exists() {
        return Ok(serde_json::json!({ "success": false, "error": "Selected file does not exist" }));
    }

    let file_name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.png")
        .to_string();

    let final_path = if let Some(dest_folder) = target_folder {
        if !dest_folder.trim().is_empty() {
            let dest_dir = std::path::Path::new(&dest_folder);
            let _ = std::fs::create_dir_all(dest_dir);
            let dest_file = dest_dir.join(&file_name);
            if let Err(e) = std::fs::copy(src_path, &dest_file) {
                eprintln!("[pick_local_file] Failed to copy file to target dir: {}, using original path", e);
                selected_path
            } else {
                dest_file.to_string_lossy().to_string()
            }
        } else {
            selected_path
        }
    } else {
        selected_path
    };

    let scope = app.asset_protocol_scope();
    let _ = scope.allow_file(std::path::Path::new(&final_path));

    Ok(serde_json::json!({
        "success": true,
        "image": final_path,
        "name": file_name,
        "isLocal": true
    }))
}

#[tauri::command]
async fn allow_comfy_directories(
    app: AppHandle,
    input_dir: Option<String>,
    output_dir: Option<String>,
) -> Result<bool, String> {
    let scope = app.asset_protocol_scope();
    if let Some(ref inp) = input_dir {
        if !inp.trim().is_empty() {
            let p = std::path::Path::new(inp);
            let _ = scope.allow_directory(p, true);
        }
    }
    if let Some(ref out) = output_dir {
        if !out.trim().is_empty() {
            let p = std::path::Path::new(out);
            let _ = scope.allow_directory(p, true);
        }
    }
    Ok(true)
}

fn get_safe_temp_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("app_cache_dir: {e}"))?
        .join("temp");
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir temp: {e}"))?;
    Ok(dir)
}

#[tauri::command]
async fn get_temp_files_info(app: AppHandle) -> Result<serde_json::Value, String> {
    let dir = get_safe_temp_dir(&app)?;
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                let native_path = path.to_string_lossy().replace('\\', "/");
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                files.push(serde_json::json!({
                    "name": name,
                    "nativePath": native_path,
                    "mtime": mtime,
                }));
            }
        }
    }
    Ok(serde_json::json!({ "success": true, "files": files }))
}

#[tauri::command]
async fn download_url_to_file(
    app: AppHandle,
    url: String,
    file_name: String,
) -> Result<String, String> {
    let parsed = Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Only HTTP/HTTPS protocols are supported".to_string());
    }
    let safe_name = std::path::Path::new(&file_name)
        .file_name()
        .ok_or_else(|| "Invalid file name".to_string())?;
    let final_path = get_safe_temp_dir(&app)?.join(safe_name);
    let resp = reqwest_like_download(&url).await.map_err(|e| e.to_string())?;
    std::fs::write(&final_path, resp).map_err(|e| format!("Failed to write file: {}", e))?;
    Ok(final_path.to_string_lossy().replace('\\', "/"))
}

async fn reqwest_like_download(url: &str) -> Result<Vec<u8>, String> {
    let client = std::process::Command::new("curl")
        .args(["-sSL", url])
        .output()
        .map_err(|e| format!("Failed to execute curl: {}", e))?;
    if client.status.success() {
        Ok(client.stdout)
    } else {
        Err(String::from_utf8_lossy(&client.stderr).to_string())
    }
}

#[tauri::command]
async fn photocraft_create_doc_from_image(
    state: State<'_, AppState>,
    image_path: String,
) -> Result<PlaceResult, String> {
    eprintln!("[Tauri] photocraft_create_doc_from_image called with: {}", image_path);
    state.client.create_doc_from_image(&image_path).await
}

#[tauri::command]
async fn photocraft_place_image(
    state: State<'_, AppState>,
    image_path: String,
    target_x: Option<i32>,
    target_y: Option<i32>,
    mode: Option<String>,
    is_shift: Option<bool>,
    is_auto_insert: Option<bool>,
    layer_bounds: Option<Vec<i32>>,
    auto_add_mask: Option<bool>,
) -> Result<PlaceResult, String> {
    eprintln!("[Tauri] photocraft_place_image called with: {}, mode: {:?}, is_shift: {:?}, is_auto_insert: {:?}, auto_add_mask: {:?}", image_path, mode, is_shift, is_auto_insert, auto_add_mask);
    state.client.place_image(&image_path, target_x, target_y, mode, is_shift, is_auto_insert, layer_bounds, auto_add_mask).await
}

#[cfg(target_os = "macos")]
fn is_photocraft_active() -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    unsafe {
        let workspace_cls = match AnyClass::get(c"NSWorkspace") {
            Some(c) => c,
            None => return false,
        };
        let workspace_cls_ptr = workspace_cls as *const AnyClass as *mut AnyObject;
        let workspace: *mut AnyObject = msg_send![workspace_cls_ptr, sharedWorkspace];
        if workspace.is_null() {
            return false;
        }
        let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
        if app.is_null() {
            return false;
        }
        let is_hidden: bool = msg_send![app, isHidden];
        if is_hidden {
            return false;
        }
        let bundle_id: *mut AnyObject = msg_send![app, bundleIdentifier];
        if !bundle_id.is_null() {
            let cstr: *const std::ffi::c_char = msg_send![bundle_id, UTF8String];
            if !cstr.is_null() {
                let s = std::ffi::CStr::from_ptr(cstr).to_str().unwrap_or("");
                if s.to_lowercase().contains("photocraft") || s.contains("comfypanel") {
                    return true;
                }
            }
        }
        let app_name: *mut AnyObject = msg_send![app, localizedName];
        if !app_name.is_null() {
            let cstr: *const std::ffi::c_char = msg_send![app_name, UTF8String];
            if !cstr.is_null() {
                let s = std::ffi::CStr::from_ptr(cstr).to_str().unwrap_or("");
                if s.to_lowercase().contains("photocraft") {
                    return true;
                }
            }
        }
        false
    }
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    let parsed = Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Only HTTP/HTTPS URLs are allowed".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_photocraft_process_running() -> bool {
    let output = std::process::Command::new("pgrep")
        .args(["-f", "PhotoCraft.app/Contents/MacOS/PhotoCraft"])
        .output();
    match output {
        Ok(out) => out.status.success(),
        Err(_) => true,
    }
}

#[cfg(target_os = "windows")]
fn is_photocraft_active() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return false;
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return false;
        }
        if pid == std::process::id() {
            return true;
        }

        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle != 0 {
            let mut path_buf = [0u16; 1024];
            let mut size = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, path_buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok != 0 && size > 0 {
                let path = String::from_utf16_lossy(&path_buf[..size as usize]);
                if let Some(exe_name) = std::path::Path::new(&path).file_name().and_then(|n| n.to_str()) {
                    let lower = exe_name.to_lowercase();
                    if lower.contains("photocraft") {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(target_os = "windows")]
fn is_photocraft_process_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let Ok(appdata) = std::env::var("APPDATA") else {
        return false;
    };
    let instance_file = std::path::Path::new(&appdata)
        .join("Photocraft")
        .join("instance.json");
    let Ok(content) = std::fs::read_to_string(&instance_file) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else {
        return false;
    };
    let Some(pid) = v.get("pid").and_then(|x| x.as_u64()) else {
        return false;
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
        if handle == 0 {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE as u32
    }
}

fn position_window_right(win: &WebviewWindow) {
    if let Ok(Some(monitor)) = win.current_monitor() {
        let screen_size = monitor.size();
        let scale_factor = monitor.scale_factor();
        let logical_screen_w = screen_size.width as f64 / scale_factor;

        let win_size = win.outer_size().unwrap_or(tauri::PhysicalSize::new(320, 960));
        let win_w = win_size.width as f64 / scale_factor;

        let target_x = (logical_screen_w - win_w).max(0.0);
        let target_y = 0.0;

        let _ = win.set_position(LogicalPosition::new(target_x, target_y));
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn start_lifecycle_tracker(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_visible = false;
        let mut pc_ever_ran = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let running = is_photocraft_process_running();
            if running {
                pc_ever_ran = true;
            } else if pc_ever_ran && !IS_RESTARTING_PHOTOCRAFT.load(Ordering::SeqCst) {
                println!("[ComfyPanel] PhotoCraft process exited. Exiting ComfyPanel...");
                app.exit(0);
                break;
            }

            let active = is_photocraft_active();
            if active != last_visible {
                last_visible = active;
                if let Some(win) = app.get_webview_window("main") {
                    if active {
                        let _ = win.show();
                        let _ = win.set_always_on_top(true);
                    } else {
                        let _ = win.hide();
                    }
                }
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn apply_non_activating_macos(win: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const NS_NONACTIVATING_PANEL_MASK: usize = 128;
    const NS_FLOATING_WINDOW_LEVEL: isize = 3;

    let handle = match win.window_handle() {
        Ok(h) => h,
        Err(_) => return,
    };
    let ns_view = match handle.as_raw() {
        RawWindowHandle::AppKit(h) => h.ns_view.as_ptr() as *mut AnyObject,
        _ => return,
    };

    unsafe {
        let ns_win: *mut AnyObject = msg_send![ns_view, window];
        if !ns_win.is_null() {
            use std::sync::Once;
            static REGISTER_PANEL_CLASS: Once = Once::new();

            extern "C" fn yes_getter(_this: *mut AnyObject, _cmd: *const std::ffi::c_void) -> bool {
                true
            }

            REGISTER_PANEL_CLASS.call_once(|| {
                extern "C" {
                    fn objc_allocateClassPair(superclass: *const AnyClass, name: *const std::ffi::c_char, extraBytes: usize) -> *mut AnyClass;
                    fn objc_registerClassPair(cls: *mut AnyClass);
                    fn class_addMethod(
                        cls: *mut AnyClass,
                        name: *const std::ffi::c_void,
                        imp: extern "C" fn(*mut AnyObject, *const std::ffi::c_void) -> bool,
                        types: *const std::ffi::c_char,
                    ) -> bool;
                    fn sel_registerName(str: *const std::ffi::c_char) -> *const std::ffi::c_void;
                }

                if let Some(panel_class) = AnyClass::get(c"NSPanel") {
                    let new_cls = objc_allocateClassPair(panel_class as *const AnyClass, c"TurboBarPanel".as_ptr() as *const _, 0);
                    if !new_cls.is_null() {
                        let sel_key = sel_registerName(c"canBecomeKeyWindow".as_ptr() as *const _);
                        let types = c"c@:".as_ptr() as *const _;
                        class_addMethod(new_cls, sel_key, yes_getter, types);
                        objc_registerClassPair(new_cls);
                    }
                }
            });

            if let Some(turbo_panel_class) = AnyClass::get(c"TurboBarPanel") {
                extern "C" {
                    fn object_setClass(obj: *mut AnyObject, cls: *const AnyClass) -> *const AnyClass;
                }
                object_setClass(ns_win, turbo_panel_class);
            }

            let mask: usize = msg_send![ns_win, styleMask];
            let _: () = msg_send![ns_win, setStyleMask: mask | NS_NONACTIVATING_PANEL_MASK];
            let _: () = msg_send![ns_win, setLevel: NS_FLOATING_WINDOW_LEVEL];
            let _: () = msg_send![ns_win, setBecomesKeyOnlyIfNeeded: true];
            let _: () = msg_send![ns_win, setHidesOnDeactivate: false];
            let _: () = msg_send![ns_win, setFloatingPanel: true];
            let _: () = msg_send![ns_win, setAcceptsMouseMovedEvents: true];
            let _: () = msg_send![ns_win, setCollectionBehavior: 2usize | 256usize];
        }
    }
}

#[cfg(target_os = "windows")]
fn apply_non_activating_windows(win: &tauri::WebviewWindow) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    };

    let handle = match win.window_handle() {
        Ok(h) => h,
        Err(_) => return,
    };
    let hwnd = match handle.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get() as isize,
        _ => return,
    };

    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
    }
}

fn main() {
    let client = Arc::new(PhotocraftClient::new());

    client.ensure_env_configured();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.set_focus();
            }
        }))
        .manage(AppState { client })
        .invoke_handler(tauri::generate_handler![
            photocraft_get_status,
            photocraft_get_cache_dir,
            photocraft_get_doc_info,
            photocraft_export_document,
            photocraft_create_doc_from_image,
            photocraft_place_image,
            check_file_exists,
            http_proxy,
            download_url_to_file,
            bridge_navigate,
            bridge_toggle_view,
            bridge_send,
            open_external_url,
            fs_read_data_file,
            fs_write_data_file,
            fs_read_binary_file,
            get_temp_files_info,
            pick_local_file,
            allow_comfy_directories
        ])
        .setup(|app| {

            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                if let Ok(cache_dir) = app.path().app_cache_dir() {
                    let net_cache = cache_dir.join("WebKit").join("NetworkCache");
                    if net_cache.exists() {
                        let _ = std::fs::remove_dir_all(&net_cache);
                    }
                }
            }
            #[cfg(target_os = "windows")]
            if let Ok(local_data_dir) = app.path().app_local_data_dir() {
                let web_cache = local_data_dir
                    .join("EBWebView")
                    .join("Default")
                    .join("Cache");
                if web_cache.exists() {
                    let _ = std::fs::remove_dir_all(&web_cache);
                }
            }

            if let Some(win) = app.get_webview_window("main") {
                position_window_right(&win);
            }

            if let Some(win) = app.get_webview_window("turbo") {
                #[cfg(target_os = "macos")]
                apply_non_activating_macos(&win);

                #[cfg(target_os = "windows")]
                apply_non_activating_windows(&win);
            }

            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let handle = app.handle().clone();

            if let Ok(temp_dir) = get_safe_temp_dir(&handle) {
                let _ = app.asset_protocol_scope().allow_directory(temp_dir, true);
            }

            #[cfg(any(target_os = "macos", target_os = "windows"))]
            {
                ensure_photocraft_control_started();
                start_lifecycle_tracker(handle);
            }

            let version_item = MenuItem::with_id(
                app,
                "version",
                format!("Version {}", app.package_info().version),
                false,
                None::<&str>,
            )?;
            let toggle = MenuItem::with_id(app, "toggle", "Show / Hide ComfyPanel", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit ComfyPanel", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&version_item, &toggle, &quit])?;

            let tray_img = image::load_from_memory(include_bytes!("../icons/tray-icon.png"))
                .expect("failed to load tray icon")
                .into_rgba8();
            let (w, h) = tray_img.dimensions();
            let tray_icon = Image::new_owned(tray_img.into_raw(), w, h);
            TrayIconBuilder::new()
                .icon(tray_icon)
                .icon_as_template(true)
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(move |app, event| {
                    match event.id().as_ref() {
                        "toggle" => {
                            if let Some(win) = app.get_webview_window("main") {
                                if let Ok(visible) = win.is_visible() {
                                    if visible {
                                        let _ = win.hide();
                                    } else {
                                        let _ = win.show();
                                        let _ = win.set_always_on_top(true);
                                    }
                                }
                            }
                        }
                        "quit" => {
                            app.exit(0);
                        }
                        _ => {}
                    }
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {

            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running ComfyPanel");
}