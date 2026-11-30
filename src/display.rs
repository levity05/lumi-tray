use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use windows::core::{BSTR, PCWSTR, VARIANT};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, QueryDisplayConfig, SetMonitorBrightness,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, CreateDCW, DeleteDC, EnumDisplayMonitors, EnumDisplaySettingsW,
    GetMonitorInfoW, CDS_NORESET, CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY, DEVMODEW,
    DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, DM_POSITION,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Wmi::{
    IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};
use windows::Win32::UI::ColorSystem::SetDeviceGammaRamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessMethod {
    DdcCi,
    Wmi,
    SoftwareGamma,
    Unavailable,
}

impl BrightnessMethod {
    pub fn badge(self) -> &'static str {
        match self {
            Self::DdcCi => "DDC/CI",
            Self::Wmi => "WMI",
            Self::SoftwareGamma => "Soft",
            Self::Unavailable => "Н/Д",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Resolution {
    pub fn label(self) -> String {
        format!("{} × {}", self.width, self.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub id: String,
    pub device_name: String,
    pub friendly_name: String,
    pub is_primary: bool,
    pub hmonitor_raw: isize,
    pub brightness: u32,
    pub brightness_method: BrightnessMethod,
    pub current_mode: DisplayMode,
    /// Map from Resolution -> sorted unique refresh rates (descending)
    pub modes_by_res: BTreeMap<Resolution, Vec<u32>>,
    /// Resolutions sorted descending by pixel count
    pub resolutions_desc: Vec<Resolution>,
}

impl MonitorInfo {
    pub fn current_resolution(&self) -> Resolution {
        Resolution {
            width: self.current_mode.width,
            height: self.current_mode.height,
        }
    }

    pub fn available_hz_for_current_res(&self) -> Vec<u32> {
        self.modes_by_res
            .get(&self.current_resolution())
            .cloned()
            .unwrap_or_else(|| vec![self.current_mode.refresh_hz])
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide_null(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

/// Maps GDI device name (e.g. `\\.\DISPLAY1`) to friendly monitor name via DisplayConfig API.
fn query_friendly_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let mut path_count: u32 = 0;
        let mut mode_count: u32 = 0;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .is_err()
        {
            return map;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return map;
        }

        for path in paths.iter().take(path_count as usize) {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src_name.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            src_name.header.adapterId = path.sourceInfo.adapterId;
            src_name.header.id = path.sourceInfo.id;

            let mut tgt_name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt_name.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            tgt_name.header.adapterId = path.targetInfo.adapterId;
            tgt_name.header.id = path.targetInfo.id;

            if DisplayConfigGetDeviceInfo(&mut src_name.header) == 0
                && DisplayConfigGetDeviceInfo(&mut tgt_name.header) == 0
            {
                let gdi_name = from_wide_null(&src_name.viewGdiDeviceName);
                let friendly = from_wide_null(&tgt_name.monitorFriendlyDeviceName);
                if !gdi_name.is_empty() && !friendly.is_empty() {
                    map.insert(gdi_name, friendly);
                }
            }
        }
    }
    map
}

fn get_ddc_brightness(hmonitor: HMONITOR) -> Option<u32> {
    unsafe {
        let mut count: u32 = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).is_err() || count == 0 {
            return None;
        }
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut phys).is_err() {
            return None;
        }
        let mut min_b: u32 = 0;
        let mut cur_b: u32 = 0;
        let mut max_b: u32 = 0;
        let ok = GetMonitorBrightness(phys[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b)
            != 0;
        let _ = DestroyPhysicalMonitors(&phys);
        if ok && max_b > min_b {
            let pct = ((cur_b.saturating_sub(min_b) as f64) / ((max_b - min_b) as f64) * 100.0)
                .round() as u32;
            Some(pct.min(100))
        } else if ok {
            Some(cur_b.min(100))
        } else {
            None
        }
    }
}

fn set_ddc_brightness(hmonitor: HMONITOR, percent: u32) -> bool {
    let percent = percent.min(100);
    unsafe {
        let mut count: u32 = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).is_err() || count == 0 {
            return false;
        }
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut phys).is_err() {
            return false;
        }
        let mut min_b: u32 = 0;
        let mut cur_b: u32 = 0;
        let mut max_b: u32 = 100;
        let has_range =
            GetMonitorBrightness(phys[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0;
        let target = if has_range && max_b > min_b {
            min_b + (((max_b - min_b) as f64) * (percent as f64 / 100.0)).round() as u32
        } else {
            percent
        };
        let ok = SetMonitorBrightness(phys[0].hPhysicalMonitor, target) != 0;
        let _ = DestroyPhysicalMonitors(&phys);
        ok
    }
}

fn wmi_connect() -> Option<IWbemServices> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let ns = BSTR::from("ROOT\\WMI");
        let services = locator
            .ConnectServer(&ns, &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;
        let _ = CoSetProxyBlanket(
            &services,
            10, // RPC_C_AUTHN_WINNT
            0,  // RPC_C_AUTHZ_NONE
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        Some(services)
    }
}

fn get_wmi_brightness() -> Option<u32> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let did_init = init.is_ok();
        let res = (|| -> Option<u32> {
            let services = wmi_connect()?;
            let enumerator = services
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness"),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .ok()?;
            let mut objs = [None];
            let mut returned = 0;
            if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_ok() && returned > 0 {
                if let Some(obj) = &objs[0] {
                    let mut var = VARIANT::default();
                    let prop = to_wide_null("CurrentBrightness");
                    if obj.Get(PCWSTR(prop.as_ptr()), 0, &mut var, None, None).is_ok() {
                        if let Ok(val) = i32::try_from(&var) {
                            return Some((val.clamp(0, 100)) as u32);
                        }
                    }
                }
            }
            None
        })();
        if did_init {
            CoUninitialize();
        }
        res
    }
}

fn set_wmi_brightness(percent: u32) -> bool {
    let percent = percent.min(100);
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let did_init = init.is_ok();
        let ok = (|| -> Option<bool> {
            let services = wmi_connect()?;
            let enumerator = services
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods"),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .ok()?;
            let mut objs = [None];
            let mut returned = 0;
            if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_err() || returned == 0 {
                return Some(false);
            }
            let obj = objs[0].as_ref()?;
            let mut path_var = VARIANT::default();
            let path_prop = to_wide_null("__PATH");
            obj.Get(PCWSTR(path_prop.as_ptr()), 0, &mut path_var, None, None)
                .ok()?;
            let obj_path = BSTR::try_from(&path_var).ok()?;

            let mut class_obj = None;
            services
                .GetObject(
                    &BSTR::from("WmiMonitorBrightnessMethods"),
                    Default::default(),
                    None,
                    Some(&mut class_obj),
                    None,
                )
                .ok()?;
            let class_obj = class_obj?;
            let method_name = to_wide_null("WmiSetBrightness");
            let mut in_params_def = None;
            class_obj
                .GetMethod(PCWSTR(method_name.as_ptr()), 0, &mut in_params_def, std::ptr::null_mut())
                .ok()?;
            let in_params = in_params_def?.SpawnInstance(0).ok()?;

            let timeout_name = to_wide_null("Timeout");
            let timeout_val = VARIANT::from(0u32);
            in_params
                .Put(PCWSTR(timeout_name.as_ptr()), 0, &timeout_val, 0)
                .ok()?;

            let bright_name = to_wide_null("Brightness");
            let bright_val = VARIANT::from(percent as u8);
            in_params
                .Put(PCWSTR(bright_name.as_ptr()), 0, &bright_val, 0)
                .ok()?;

            services
                .ExecMethod(
                    &obj_path,
                    &BSTR::from("WmiSetBrightness"),
                    Default::default(),
                    None,
                    &in_params,
                    None,
                    None,
                )
                .is_ok()
                .then_some(true)
        })()
        .unwrap_or(false);
        if did_init {
            CoUninitialize();
        }
        ok
    }
}

fn set_gamma_brightness(device_name: &str, percent: u32) -> bool {
    let percent = percent.clamp(10, 100);
    let factor = percent as f64 / 100.0;
    let mut ramp = [[0u16; 256]; 3];
    for i in 0..256 {
        let val = ((i as f64) * 256.0 * factor).round().clamp(0.0, 65535.0) as u16;
        ramp[0][i] = val;
        ramp[1][i] = val;
        ramp[2][i] = val;
    }
    unsafe {
        let wide_dev = to_wide_null(device_name);
        let hdc = CreateDCW(
            PCWSTR::null(),
            PCWSTR(wide_dev.as_ptr()),
            PCWSTR::null(),
            None,
        );
        if hdc.is_invalid() {
            return false;
        }
        let ok = SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const _) != BOOL(0);
        let _ = DeleteDC(hdc);
        ok
    }
}

fn query_display_modes(device_name: &str) -> (DisplayMode, BTreeMap<Resolution, Vec<u32>>) {
    let wide = to_wide_null(device_name);
    let mut current = DisplayMode {
        width: 1920,
        height: 1080,
        refresh_hz: 60,
    };
    let mut modes_by_res: BTreeMap<Resolution, Vec<u32>> = BTreeMap::new();

    unsafe {
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            current = DisplayMode {
                width: dm.dmPelsWidth,
                height: dm.dmPelsHeight,
                refresh_hz: dm.dmDisplayFrequency,
            };
        }

        let mut mode_idx: u32 = 0;
        loop {
            let mut m = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !EnumDisplaySettingsW(
                PCWSTR(wide.as_ptr()),
                windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                &mut m,
            )
            .as_bool()
            {
                break;
            }
            mode_idx += 1;

            // Only keep 32-bit, non-interlaced, >= 50 Hz, >= 1024x720 (or >= 800x600 if current) modes
            let is_interlaced = (m.Anonymous2.dmDisplayFlags & 0x0000_0002) != 0;
            if !is_interlaced
                && m.dmBitsPerPel >= 32
                && m.dmPelsWidth >= 800
                && m.dmPelsHeight >= 600
                && m.dmDisplayFrequency >= 50
            {
                let res = Resolution {
                    width: m.dmPelsWidth,
                    height: m.dmPelsHeight,
                };
                let entry = modes_by_res.entry(res).or_default();
                if !entry.contains(&m.dmDisplayFrequency) {
                    entry.push(m.dmDisplayFrequency);
                }
            }
        }
    }

    for rates in modes_by_res.values_mut() {
        rates.sort_unstable_by(|a, b| b.cmp(a));
    }

    (current, modes_by_res)
}

/// Safely applies a display mode to `device_name`:
/// 1. Validates with `CDS_TEST` first so invalid timings are rejected before touching hardware.
/// 2. Re-stitches adjacent monitors' `dmPosition` so multi-monitor desktops never develop gaps or overlaps.
/// 3. If `persist_to_registry` is false, applies temporarily (safe for 15s confirmation);
///    if true, commits with `CDS_UPDATEREGISTRY`.
pub fn apply_display_mode(
    device_name: &str,
    mode: DisplayMode,
    all_device_names: &[String],
    persist_to_registry: bool,
) -> Result<(), String> {
    let wide = to_wide_null(device_name);
    unsafe {
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return Err("Не удалось прочитать текущий режим экрана".into());
        }

        let old_pos = dm.Anonymous1.Anonymous2.dmPosition;
        let old_right = old_pos.x + dm.dmPelsWidth as i32;
        let width_delta = mode.width as i32 - dm.dmPelsWidth as i32;

        dm.dmPelsWidth = mode.width;
        dm.dmPelsHeight = mode.height;
        dm.dmDisplayFrequency = mode.refresh_hz;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;

        // Step 1: Dry-run test before touching the display
        let test_res = ChangeDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            Some(&dm),
            None,
            CDS_TEST,
            None,
        );
        if test_res != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("Режим не поддерживается драйвером ({:?})", test_res));
        }

        // Note: Windows requires CDS_UPDATEREGISTRY whenever CDS_NORESET is set
        // (passing CDS_NORESET alone returns DISP_CHANGE_BADFLAGS / -4).
        if !persist_to_registry {
            let res = ChangeDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                Some(&dm),
                None,
                CDS_TYPE(0),
                None,
            );
            return if res == DISP_CHANGE_SUCCESSFUL {
                Ok(())
            } else {
                Err(format!("Windows вернула код ошибки {:?}", res))
            };
        }

        let stage_flags = CDS_UPDATEREGISTRY | CDS_NORESET;

        // Step 2: Stage target monitor change
        let stage_res = ChangeDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            Some(&dm),
            None,
            stage_flags,
            None,
        );
        if stage_res != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("Windows вернула код ошибки {:?}", stage_res));
        }

        // Step 3: If width changed in a multi-monitor setup, re-stitch monitors positioned to the right
        if width_delta != 0 && all_device_names.len() > 1 {
            for other in all_device_names {
                if other == device_name {
                    continue;
                }
                let other_wide = to_wide_null(other);
                let mut odm = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                if EnumDisplaySettingsW(
                    PCWSTR(other_wide.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut odm,
                )
                .as_bool()
                {
                    let opos = odm.Anonymous1.Anonymous2.dmPosition;
                    if opos.x >= old_right {
                        odm.Anonymous1.Anonymous2.dmPosition.x = opos.x + width_delta;
                        odm.dmFields = DM_POSITION;
                        let _ = ChangeDisplaySettingsExW(
                            PCWSTR(other_wide.as_ptr()),
                            Some(&odm),
                            None,
                            stage_flags,
                            None,
                        );
                    }
                }
            }
        }

        // Step 4: Atomically commit all staged monitor changes together
        let commit_res = ChangeDisplaySettingsExW(
            PCWSTR::null(),
            None,
            None,
            CDS_TYPE(0),
            None,
        );
        if commit_res == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(format!("Не удалось применить режим ({:?})", commit_res))
        }
    }
}

pub fn enumerate_monitors(allow_software_gamma: bool) -> Vec<MonitorInfo> {
    let friendly_map = query_friendly_names();
    let mut raw_monitors: Vec<(HMONITOR, String, bool)> = Vec::new();

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<(HMONITOR, String, bool)>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _ as *mut _).as_bool() {
            let dev_name = from_wide_null(&info.szDevice);
            let is_primary = (info.monitorInfo.dwFlags & 1) != 0;
            list.push((hmonitor, dev_name, is_primary));
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut raw_monitors as *mut _ as isize),
        );
    }

    // Sort primary monitor first, then by device name
    raw_monitors.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));

    let wmi_brightness = get_wmi_brightness();
    let mut wmi_assigned = false;
    let mut monitors = Vec::new();

    for (idx, (hmon, device_name, is_primary)) in raw_monitors.into_iter().enumerate() {
        let friendly_name = friendly_map
            .get(&device_name)
            .cloned()
            .unwrap_or_else(|| format!("Экран {}", idx + 1));

        let (brightness, brightness_method) = if let Some(b) = get_ddc_brightness(hmon) {
            (b, BrightnessMethod::DdcCi)
        } else if !wmi_assigned {
            if let Some(wb) = wmi_brightness {
                wmi_assigned = true;
                (wb, BrightnessMethod::Wmi)
            } else if allow_software_gamma {
                (100, BrightnessMethod::SoftwareGamma)
            } else {
                (100, BrightnessMethod::Unavailable)
            }
        } else if allow_software_gamma {
            (100, BrightnessMethod::SoftwareGamma)
        } else {
            (100, BrightnessMethod::Unavailable)
        };

        let (current_mode, modes_by_res) = query_display_modes(&device_name);
        let mut resolutions_desc: Vec<Resolution> = modes_by_res.keys().copied().collect();
        resolutions_desc.sort_by(|a, b| {
            (b.width as u64 * b.height as u64)
                .cmp(&(a.width as u64 * a.height as u64))
                .then_with(|| b.width.cmp(&a.width))
        });

        monitors.push(MonitorInfo {
            id: device_name.clone(),
            device_name,
            friendly_name,
            is_primary,
            hmonitor_raw: hmon.0 as isize,
            brightness,
            brightness_method,
            current_mode,
            modes_by_res,
            resolutions_desc,
        });
    }

    monitors
}

#[derive(Debug, Clone)]
pub struct BrightnessJob {
    pub monitor_id: String,
    pub device_name: String,
    pub hmonitor_raw: isize,
    pub method: BrightnessMethod,
    pub value: u32,
}

/// Asynchronous worker that coalesces rapid slider drags so DDC/CI I2C latency never stutters the UI.
pub struct BrightnessWorker {
    tx: Sender<BrightnessJob>,
}

impl BrightnessWorker {
    pub fn spawn() -> Self {
        let (tx, rx): (Sender<BrightnessJob>, Receiver<BrightnessJob>) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut latest: HashMap<String, BrightnessJob> = HashMap::new();
                latest.insert(first.monitor_id.clone(), first);
                // Drain queued updates and keep only the latest target per monitor
                while let Ok(next) = rx.try_recv() {
                    latest.insert(next.monitor_id.clone(), next);
                }
                for job in latest.into_values() {
                    match job.method {
                        BrightnessMethod::DdcCi => {
                            let hmon = HMONITOR(job.hmonitor_raw as *mut std::ffi::c_void);
                            set_ddc_brightness(hmon, job.value);
                        }
                        BrightnessMethod::Wmi => {
                            set_wmi_brightness(job.value);
                        }
                        BrightnessMethod::SoftwareGamma => {
                            set_gamma_brightness(&job.device_name, job.value);
                        }
                        BrightnessMethod::Unavailable => {}
                    }
                }
            }
        });
        Self { tx }
    }

    pub fn set(&self, monitor: &MonitorInfo, value: u32) {
        if monitor.brightness_method == BrightnessMethod::Unavailable {
            return;
        }
        let _ = self.tx.send(BrightnessJob {
            monitor_id: monitor.id.clone(),
            device_name: monitor.device_name.clone(),
            hmonitor_raw: monitor.hmonitor_raw,
            method: monitor.brightness_method,
            value: value.min(100),
        });
    }
}
