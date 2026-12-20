//! Windows Services SCM scanner & mutator.
//!
//! Microsoft system service classification follows a multi-signal chain:
//! 1. Per-user service flags (`SERVICE_USER_SERVICE` / `SERVICE_USERSERVICE_INSTANCE`).
//! 2. `svchost.exe` host resolution via `HKLM\SYSTEM\CurrentControlSet\Services\<svc>\Parameters\ServiceDll`.
//! 3. Path-cached binary inspection (`CompanyName` + Windows Catalog / Authenticode signature).
//! 4. PPL protection detection (`SERVICE_CONFIG_LAUNCH_PROTECTED`) -> read-only guard.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW,
    QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatusEx,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SC_STATUS_PROCESS_INFO,
    SERVICE_AUTO_START, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_LAUNCH_PROTECTED, SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO,
    SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_DISABLED, SERVICE_LAUNCH_PROTECTED_INFO,
    SERVICE_NO_CHANGE, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
    SERVICE_START_TYPE, SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOP,
    SERVICE_STOPPED, SERVICE_WIN32, StartServiceW,
};
use windows::core::PCWSTR;

use super::{
    BinaryMeta, ServiceAction, ServiceItem, ServiceStartType, expand_env, extract_app_icon,
    extract_exe_path, format_pwstr, inspect_binary,
};
use crate::wide;

const SERVICE_USER_SERVICE_FLAG: u32 = 0x0000_0040;
const SERVICE_USERSERVICE_INSTANCE_FLAG: u32 = 0x0000_0080;

pub fn scan_services(
    lang: candykit_core::i18n::Lang,
    cache: &mut HashMap<String, BinaryMeta>,
) -> Vec<ServiceItem> {
    let Ok(scm) = (unsafe {
        OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
        )
    }) else {
        return Vec::new();
    };

    let mut needed = 0u32;
    let mut returned = 0u32;
    let mut resume = 0u32;
    let _ = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut needed,
            &mut returned,
            Some(&mut resume),
            PCWSTR::null(),
        )
    };
    if needed == 0 {
        unsafe {
            let _ = CloseServiceHandle(scm);
        }
        return Vec::new();
    }

    let byte_len = needed as usize + 4096;
    let mut buf = vec![0u64; byte_len.div_ceil(8)];
    // Retry with a larger buffer (from offset 0) while services keep appearing
    // between the size probe and the real enumeration.
    let mut attempt = 0;
    loop {
        resume = 0;
        let ok = unsafe {
            let raw = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(raw),
                &mut needed,
                &mut returned,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        if ok.is_ok() {
            break;
        }
        let more = windows::core::Error::from_thread().code() == ERROR_MORE_DATA.to_hresult();
        attempt += 1;
        if !more || attempt >= 4 {
            unsafe {
                let _ = CloseServiceHandle(scm);
            }
            return Vec::new();
        }
        let grow = (buf.len() * 8)
            .saturating_add(needed as usize)
            .saturating_add(16 * 1024);
        buf = vec![0u64; grow.div_ceil(8)];
    }

    let max_entries = (buf.len() * 8) / std::mem::size_of::<ENUM_SERVICE_STATUS_PROCESSW>();
    let entries = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
            (returned as usize).min(max_entries),
        )
    };

    let unknown_pub =
        candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupUnknownPublisher);
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    let mut out = Vec::with_capacity(entries.len());

    for entry in entries {
        let svc_name = format_pwstr(entry.lpServiceName);
        if svc_name.is_empty() {
            continue;
        }
        let disp_name = {
            let s = format_pwstr(entry.lpDisplayName);
            if s.is_empty() { svc_name.clone() } else { s }
        };
        let status = &entry.ServiceStatusProcess;
        let running = status.dwCurrentState == SERVICE_RUNNING;
        let pid = if running && status.dwProcessId > 0 {
            Some(status.dwProcessId)
        } else {
            None
        };
        let is_user_svc = (status.dwServiceType.0
            & (SERVICE_USER_SERVICE_FLAG | SERVICE_USERSERVICE_INSTANCE_FLAG))
            != 0;

        let mut binary_path = String::new();
        let mut account = String::new();
        let mut start_type = ServiceStartType::Manual;
        let mut description = String::new();
        let mut is_protected = false;

        if let Ok(h_svc) = unsafe {
            OpenServiceW(
                scm,
                PCWSTR(wide(&svc_name).as_ptr()),
                SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS,
            )
        } {
            let mut cfg_needed = 0u32;
            let _ = unsafe { QueryServiceConfigW(h_svc, None, 0, &mut cfg_needed) };
            if cfg_needed as usize >= std::mem::size_of::<QUERY_SERVICE_CONFIGW>()
                && cfg_needed <= 32768
            {
                let mut cfg_buf = vec![0u64; (cfg_needed as usize).div_ceil(8)];
                if unsafe {
                    QueryServiceConfigW(
                        h_svc,
                        Some(cfg_buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
                        (cfg_buf.len() * 8) as u32,
                        &mut cfg_needed,
                    )
                }
                .is_ok()
                {
                    let cfg = unsafe { &*cfg_buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() };
                    binary_path = format_pwstr(cfg.lpBinaryPathName);
                    account = format_pwstr(cfg.lpServiceStartName);
                    start_type = match cfg.dwStartType {
                        SERVICE_AUTO_START => ServiceStartType::Auto,
                        SERVICE_DISABLED => ServiceStartType::Disabled,
                        _ => ServiceStartType::Manual,
                    };
                }
            }

            // Delayed Auto-Start flag
            if start_type == ServiceStartType::Auto {
                let mut info = SERVICE_DELAYED_AUTO_START_INFO::default();
                let mut d_needed = 0u32;
                let ok = unsafe {
                    let raw = std::slice::from_raw_parts_mut(
                        (&mut info as *mut SERVICE_DELAYED_AUTO_START_INFO).cast::<u8>(),
                        std::mem::size_of::<SERVICE_DELAYED_AUTO_START_INFO>(),
                    );
                    QueryServiceConfig2W(
                        h_svc,
                        SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                        Some(raw),
                        &mut d_needed,
                    )
                };
                if ok.is_ok() && info.fDelayedAutostart.as_bool() {
                    start_type = ServiceStartType::DelayedAuto;
                }
            }

            // PPL Protected service flag
            let mut prot_info = SERVICE_LAUNCH_PROTECTED_INFO::default();
            let mut p_needed = 0u32;
            let prot_ok = unsafe {
                let raw = std::slice::from_raw_parts_mut(
                    (&mut prot_info as *mut SERVICE_LAUNCH_PROTECTED_INFO).cast::<u8>(),
                    std::mem::size_of::<SERVICE_LAUNCH_PROTECTED_INFO>(),
                );
                QueryServiceConfig2W(
                    h_svc,
                    SERVICE_CONFIG_LAUNCH_PROTECTED,
                    Some(raw),
                    &mut p_needed,
                )
            };
            if prot_ok.is_ok() {
                is_protected = prot_info.dwLaunchProtected != 0;
            }

            // Description
            let mut desc_needed = 0u32;
            let _ = unsafe {
                QueryServiceConfig2W(h_svc, SERVICE_CONFIG_DESCRIPTION, None, &mut desc_needed)
            };
            if desc_needed as usize >= std::mem::size_of::<SERVICE_DESCRIPTIONW>()
                && desc_needed <= 16384
            {
                let mut desc_buf = vec![0u64; (desc_needed as usize).div_ceil(8)];
                if unsafe {
                    let raw = std::slice::from_raw_parts_mut(
                        desc_buf.as_mut_ptr().cast::<u8>(),
                        desc_buf.len() * 8,
                    );
                    QueryServiceConfig2W(
                        h_svc,
                        SERVICE_CONFIG_DESCRIPTION,
                        Some(raw),
                        &mut desc_needed,
                    )
                }
                .is_ok()
                {
                    let d = unsafe { &*desc_buf.as_ptr().cast::<SERVICE_DESCRIPTIONW>() };
                    description = format_pwstr(d.lpDescription);
                }
            }

            unsafe {
                let _ = CloseServiceHandle(h_svc);
            }
        }

        // Resolve svchost.exe -> Parameters\ServiceDll so third-party svchost services aren't misclassified.
        let exe_path = extract_exe_path(&binary_path);
        let resolved_binary = if exe_path.to_ascii_lowercase().ends_with("\\svchost.exe") {
            let param_key = format!("SYSTEM\\CurrentControlSet\\Services\\{svc_name}\\Parameters");
            crate::reg::read_sz(HKEY_LOCAL_MACHINE, &param_key, Some("ServiceDll"), true)
                .map(|s| expand_env(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| exe_path.clone())
        } else {
            exe_path.clone()
        };

        let meta = inspect_binary(&resolved_binary, cache, false);
        let is_microsoft = is_user_svc || meta.is_microsoft;
        let publisher = if !meta.publisher.is_empty() {
            meta.publisher
        } else if is_microsoft {
            "Microsoft Windows".into()
        } else {
            unknown_pub.to_string()
        };

        let (icon, icon_light_glyph, icon_dark_glyph) = if is_microsoft {
            (None, false, false)
        } else {
            extract_app_icon(&resolved_binary, &mut icon_cache)
        };

        out.push(ServiceItem {
            id: format!("svc:{}", svc_name.to_ascii_lowercase()),
            display_name: disp_name,
            service_name: svc_name,
            publisher,
            description,
            is_microsoft,
            is_protected,
            running,
            pid,
            start_type,
            account,
            binary_path,
            target_path: resolved_binary,
            icon,
            icon_light_glyph,
            icon_dark_glyph,
        });
    }

    unsafe {
        let _ = CloseServiceHandle(scm);
    }

    out.sort_by(|a, b| {
        a.is_microsoft
            .cmp(&b.is_microsoft)
            .then_with(|| b.running.cmp(&a.running))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });
    out
}

pub fn set_service_start_type(
    service_name: &str,
    start_type: ServiceStartType,
) -> Result<(), String> {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map_err(|e| e.to_string())?;
    let h_svc = unsafe {
        OpenServiceW(
            scm,
            PCWSTR(wide(service_name).as_ptr()),
            windows::Win32::System::Services::SERVICE_CHANGE_CONFIG,
        )
    };
    let h_svc = match h_svc {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                let _ = CloseServiceHandle(scm);
            }
            return Err(e.to_string());
        }
    };

    let win_start: SERVICE_START_TYPE = match start_type {
        ServiceStartType::Auto | ServiceStartType::DelayedAuto => SERVICE_AUTO_START,
        ServiceStartType::Manual => SERVICE_DEMAND_START,
        ServiceStartType::Disabled => SERVICE_DISABLED,
    };

    let res = unsafe {
        ChangeServiceConfigW(
            h_svc,
            windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            win_start,
            windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    };

    let mut final_res = res;
    if final_res.is_ok()
        && matches!(
            start_type,
            ServiceStartType::Auto | ServiceStartType::DelayedAuto
        )
    {
        let info = SERVICE_DELAYED_AUTO_START_INFO {
            fDelayedAutostart: windows_core::BOOL::from(
                start_type == ServiceStartType::DelayedAuto,
            ),
        };
        final_res = unsafe {
            ChangeServiceConfig2W(
                h_svc,
                SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                Some((&info as *const SERVICE_DELAYED_AUTO_START_INFO).cast()),
            )
        };
    }

    unsafe {
        let _ = CloseServiceHandle(h_svc);
        let _ = CloseServiceHandle(scm);
    }
    final_res.map_err(|e| e.to_string())
}

pub fn control_service(service_name: &str, action: ServiceAction) -> Result<(), String> {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map_err(|e| e.to_string())?;
    let access = match action {
        ServiceAction::Start => SERVICE_START,
        ServiceAction::Stop => SERVICE_STOP,
        ServiceAction::Restart => SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS,
    };
    let h_svc = match unsafe { OpenServiceW(scm, PCWSTR(wide(service_name).as_ptr()), access) } {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                let _ = CloseServiceHandle(scm);
            }
            return Err(e.to_string());
        }
    };

    let result = match action {
        ServiceAction::Start => unsafe { StartServiceW(h_svc, None) }.map_err(|e| e.to_string()),
        ServiceAction::Stop => {
            let mut st = SERVICE_STATUS::default();
            unsafe { ControlService(h_svc, SERVICE_CONTROL_STOP, &mut st) }
                .map_err(|e| e.to_string())
        }
        ServiceAction::Restart => {
            let mut st = SERVICE_STATUS::default();
            let stop_res = unsafe { ControlService(h_svc, SERVICE_CONTROL_STOP, &mut st) };
            let stop_err = stop_res
                .err()
                .filter(|e| e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult());
            if let Some(e) = stop_err {
                Err(e.to_string())
            } else {
                let deadline = Instant::now() + Duration::from_secs(6);
                while Instant::now() < deadline {
                    let mut ssp = SERVICE_STATUS_PROCESS::default();
                    let mut needed = 0u32;
                    let ok = unsafe {
                        let raw = std::slice::from_raw_parts_mut(
                            (&mut ssp as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
                            std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
                        );
                        QueryServiceStatusEx(h_svc, SC_STATUS_PROCESS_INFO, Some(raw), &mut needed)
                    };
                    if ok.is_ok() && ssp.dwCurrentState == SERVICE_STOPPED {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
                unsafe { StartServiceW(h_svc, None) }.map_err(|e| e.to_string())
            }
        }
    };

    unsafe {
        let _ = CloseServiceHandle(h_svc);
        let _ = CloseServiceHandle(scm);
    }
    result
}
