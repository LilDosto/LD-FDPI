//! FDPI QUIC compatibility WFP layer and legacy WFP filter cleanup.
//!
//! App-scoped dynamic WFP filters block QUIC (UDP/443) for known browsers and
//! Discord when the optional compatibility mode is enabled, and `disable_killswitch`
//! removes any legacy persistent WFP filters left behind by older versions.

#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;

const SUBLAYER_GUID: GUID = GUID {
    data1: 0x7A9E4B12,
    data2: 0x6C3D,
    data3: 0x4E81,
    data4: [0x9B, 0x2A, 0x1F, 0x8D, 0x5C, 0x4E, 0x9A, 0x01],
};

const fn filter_guid(seq: u8) -> GUID {
    GUID {
        data1: 0x7A9E4B13,
        data2: 0x6C3D,
        data3: 0x4E81,
        data4: [0x9B, 0x2A, 0x1F, 0x8D, 0x5C, 0x4E, 0x9A, seq],
    }
}

const MAX_FILTER_SEQ: u8 = 52;
const FWP_E_FILTER_NOT_FOUND: u32 = 0x8032_0003;
const FWP_E_SUBLAYER_NOT_FOUND: u32 = 0x8032_0007;

// FDPI QUIC compatibility filters use their own namespace.
const FDPI_SUBLAYER_GUID: GUID = GUID {
    data1: 0x7A9E4C12,
    data2: 0x6C3D,
    data3: 0x4E81,
    data4: [0x9B, 0x2A, 0x1F, 0x8D, 0x5C, 0x4E, 0x9A, 0x01],
};

const fn fdpi_filter_guid(seq: u8) -> GUID {
    GUID {
        data1: 0x7A9E4C13,
        data2: 0x6C3D,
        data3: 0x4E81,
        data4: [0x9B, 0x2A, 0x1F, 0x8D, 0x5C, 0x4E, 0x9A, seq],
    }
}

const FDPI_MAX_FILTER_SEQ: u8 = 200;
const FWPM_SESSION_FLAG_DYNAMIC: u32 = 0x0000_0001;
/// Dynamic FDPI WFP session handle. It MUST stay open while filters are in use.
static FDPI_ENGINE: AtomicUsize = AtomicUsize::new(0);

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

struct EngineHandle(HANDLE);

impl Drop for EngineHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = FwpmEngineClose0(self.0);
            }
        }
    }
}

impl EngineHandle {
    fn into_raw(self) -> usize {
        let raw = self.0 as usize;
        std::mem::forget(self);
        raw
    }
}

fn open_engine_with(flags: u32) -> Result<EngineHandle, String> {
    unsafe {
        let mut session_name = wide_null("LD-FDPI Persistent WFP Manager");
        let mut session: FWPM_SESSION0 = std::mem::zeroed();
        session.displayData.name = session_name.as_mut_ptr();
        session.flags = flags;
        session.txnWaitTimeoutInMSec = 5_000;

        let mut handle: HANDLE = ptr::null_mut();
        let status = FwpmEngineOpen0(ptr::null(), 10, ptr::null(), &session, &mut handle);
        if status != ERROR_SUCCESS {
            return Err(format!("FwpmEngineOpen0 başarısız: 0x{status:08X}"));
        }
        Ok(EngineHandle(handle))
    }
}

fn open_engine() -> Result<EngineHandle, String> {
    open_engine_with(0)
}

fn open_dynamic_engine() -> Result<EngineHandle, String> {
    open_engine_with(FWPM_SESSION_FLAG_DYNAMIC)
}

pub fn disable_killswitch() -> Result<(), String> {
    let engine = open_engine()?;
    unsafe {
        let status = FwpmTransactionBegin0(engine.0, 0);
        if status != ERROR_SUCCESS {
            return Err(format!("WFP TransactionBegin hatası: 0x{status:08X}"));
        }
        for seq in 1..=MAX_FILTER_SEQ {
            let guid = filter_guid(seq);
            let res = FwpmFilterDeleteByKey0(engine.0, &guid);
            if res != ERROR_SUCCESS && res != FWP_E_FILTER_NOT_FOUND {
                eprintln!("[LD-FDPI][WFP] filtre silme uyarı (seq={seq}): 0x{res:08X}");
            }
        }
        let sl = FwpmSubLayerDeleteByKey0(engine.0, &SUBLAYER_GUID);
        if sl != ERROR_SUCCESS && sl != FWP_E_SUBLAYER_NOT_FOUND {
            let _ = FwpmTransactionAbort0(engine.0);
            return Err(format!("SubLayer silinemedi: 0x{sl:08X}"));
        }
        let commit = FwpmTransactionCommit0(engine.0);
        if commit != ERROR_SUCCESS {
            let _ = FwpmTransactionAbort0(engine.0);
            return Err(format!("WFP disable commit hatası: 0x{commit:08X}"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// FDPI QUIC compatibility layer
// ---------------------------------------------------------------------------

fn fdpi_app_candidates() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut out = Vec::new();
    let mut push = |path: PathBuf| {
        if path.is_file() && !out.iter().any(|item: &PathBuf| item == &path) {
            out.push(path);
        }
    };
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(pf);
        push(base.join(r"Google\Chrome\Application\chrome.exe"));
        push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
        push(base.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
        push(base.join(r"Mozilla Firefox\firefox.exe"));
        push(base.join(r"Opera\launcher.exe"));
        push(base.join(r"Discord\Discord.exe"));
        push(base.join(r"DiscordPTB\DiscordPTB.exe"));
        push(base.join(r"DiscordCanary\DiscordCanary.exe"));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        let base = PathBuf::from(pf86);
        push(base.join(r"Google\Chrome\Application\chrome.exe"));
        push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
        push(base.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
        push(base.join(r"Mozilla Firefox\firefox.exe"));
        push(base.join(r"Opera\launcher.exe"));
        push(base.join(r"Discord\Discord.exe"));
        push(base.join(r"DiscordPTB\DiscordPTB.exe"));
        push(base.join(r"DiscordCanary\DiscordCanary.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        push(base.join(r"Programs\Opera\launcher.exe"));
        push(base.join(r"Discord\Update.exe"));
        push(base.join(r"DiscordPTB\Update.exe"));
        push(base.join(r"DiscordCanary\Update.exe"));
        for folder in ["Discord", "DiscordPTB", "DiscordCanary"] {
            let discord = base.join(folder);
            if let Ok(entries) = std::fs::read_dir(&discord) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.to_lowercase().starts_with("app-") {
                        let exe = match folder {
                            "DiscordPTB" => "DiscordPTB.exe",
                            "DiscordCanary" => "DiscordCanary.exe",
                            _ => "Discord.exe",
                        };
                        push(entry.path().join(exe));
                    }
                }
            }
        }
    }
    // WebView2 hosts (Teams, Outlook, Discord web wrappers) also use QUIC.
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        let edge = PathBuf::from(pf86).join(r"Microsoft\EdgeWebView\Application");
        if let Ok(entries) = std::fs::read_dir(&edge) {
            for entry in entries.flatten() {
                push(entry.path().join("msedgewebview2.exe"));
            }
        }
    }
    out
}

unsafe fn add_fdpi_filter(
    engine: HANDLE,
    seq: &mut u8,
    layer: GUID,
    weight: u64,
    action: FWP_ACTION_TYPE,
    name: &str,
    conditions: &mut [FWPM_FILTER_CONDITION0],
) -> Result<(), String> {
    let mut weight_value = weight;
    let mut name_w = wide_null(name);
    let mut filter: FWPM_FILTER0 = std::mem::zeroed();
    filter.filterKey = fdpi_filter_guid(*seq);
    *seq += 1;
    filter.layerKey = layer;
    filter.subLayerKey = FDPI_SUBLAYER_GUID;
    filter.displayData.name = name_w.as_mut_ptr();
    filter.flags = 0;
    filter.action.r#type = action;
    filter.weight.r#type = FWP_UINT64;
    filter.weight.Anonymous.uint64 = &mut weight_value;
    filter.numFilterConditions = conditions.len() as u32;
    filter.filterCondition = conditions.as_mut_ptr();
    let res = FwpmFilterAdd0(engine, &filter, ptr::null_mut(), ptr::null_mut());
    if res != ERROR_SUCCESS {
        return Err(format!("{name} eklenemedi: 0x{res:08X}"));
    }
    Ok(())
}

unsafe fn add_fdpi_ipv6_prefix_permit(
    engine: HANDLE,
    seq: &mut u8,
    weight: u64,
    prefix: [u8; 16],
    prefix_length: u8,
    name: &str,
) -> Result<(), String> {
    let mut addr = FWP_V6_ADDR_AND_MASK {
        addr: prefix,
        prefixLength: prefix_length,
    };
    let mut cond: FWPM_FILTER_CONDITION0 = std::mem::zeroed();
    cond.fieldKey = FWPM_CONDITION_IP_REMOTE_ADDRESS;
    cond.matchType = FWP_MATCH_EQUAL;
    cond.conditionValue.r#type = FWP_V6_ADDR_MASK;
    cond.conditionValue.Anonymous.v6AddrMask = &mut addr;
    add_fdpi_filter(
        engine,
        seq,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        weight,
        FWP_ACTION_PERMIT,
        name,
        std::slice::from_mut(&mut cond),
    )
}

unsafe fn add_fdpi_port_permit(
    engine: HANDLE,
    seq: &mut u8,
    weight: u64,
    port: u16,
    proto: u8,
    name: &str,
) -> Result<(), String> {
    let mut conds: [FWPM_FILTER_CONDITION0; 2] = std::mem::zeroed();
    conds[0].fieldKey = FWPM_CONDITION_IP_REMOTE_PORT;
    conds[0].matchType = FWP_MATCH_EQUAL;
    conds[0].conditionValue.r#type = FWP_UINT16;
    conds[0].conditionValue.Anonymous.uint16 = port;
    conds[1].fieldKey = FWPM_CONDITION_IP_PROTOCOL;
    conds[1].matchType = FWP_MATCH_EQUAL;
    conds[1].conditionValue.r#type = FWP_UINT8;
    conds[1].conditionValue.Anonymous.uint8 = proto;
    add_fdpi_filter(
        engine,
        seq,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        weight,
        FWP_ACTION_PERMIT,
        name,
        &mut conds,
    )
}

unsafe fn add_fdpi_port_block(
    engine: HANDLE,
    seq: &mut u8,
    layer: GUID,
    weight: u64,
    port: u16,
    proto: u8,
) -> Result<(), String> {
    let mut conds: [FWPM_FILTER_CONDITION0; 2] = std::mem::zeroed();
    conds[0].fieldKey = FWPM_CONDITION_IP_PROTOCOL;
    conds[0].matchType = FWP_MATCH_EQUAL;
    conds[0].conditionValue.r#type = FWP_UINT8;
    conds[0].conditionValue.Anonymous.uint8 = proto;
    conds[1].fieldKey = FWPM_CONDITION_IP_REMOTE_PORT;
    conds[1].matchType = FWP_MATCH_EQUAL;
    conds[1].conditionValue.r#type = FWP_UINT16;
    conds[1].conditionValue.Anonymous.uint16 = port;
    add_fdpi_filter(
        engine,
        seq,
        layer,
        weight,
        FWP_ACTION_BLOCK,
        "LD-FDPI Block Physical IPv6",
        &mut conds,
    )
}

/// Blocks outbound QUIC (UDP/443) only for known browser/Discord executables.
/// No global UDP/443 rule is created. Returns the number of apps covered.
pub fn enable_fdpi_quic_block() -> Result<usize, String> {
    let _ = disable_fdpi_quic_block();
    let engine = open_dynamic_engine()?;
    let apps = fdpi_app_candidates();
    if apps.is_empty() {
        return Ok(0);
    }
    let mut app_ids: Vec<*mut FWP_BYTE_BLOB> = Vec::new();
    unsafe {
        for app in &apps {
            let path = wide_null(&app.to_string_lossy());
            let mut blob: *mut FWP_BYTE_BLOB = ptr::null_mut();
            let rc = FwpmGetAppIdFromFileName0(path.as_ptr(), &mut blob);
            if rc == ERROR_SUCCESS && !blob.is_null() {
                app_ids.push(blob);
            }
        }
        if app_ids.is_empty() {
            return Ok(0);
        }
        let mut seq = 1u8;
        let status = FwpmTransactionBegin0(engine.0, 0);
        if status != ERROR_SUCCESS {
            return Err(format!("FDPI WFP TransactionBegin: 0x{status:08X}"));
        }
        let result = (|| -> Result<(), String> {
            let mut name = wide_null("LD-FDPI FDPI QUIC Sublayer");
            let mut sublayer: FWPM_SUBLAYER0 = std::mem::zeroed();
            sublayer.subLayerKey = FDPI_SUBLAYER_GUID;
            sublayer.displayData.name = name.as_mut_ptr();
            sublayer.flags = 0;
            sublayer.weight = 0xFE00;
            let res = FwpmSubLayerAdd0(engine.0, &sublayer, ptr::null_mut());
            if res != ERROR_SUCCESS {
                return Err(format!("FDPI WFP Sublayer eklenemedi: 0x{res:08X}"));
            }
            for layer in [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6] {
                // Loopback must never be blocked by the app rules.
                let mut cond: FWPM_FILTER_CONDITION0 = std::mem::zeroed();
                cond.fieldKey = FWPM_CONDITION_FLAGS;
                cond.matchType = FWP_MATCH_FLAGS_ALL_SET;
                cond.conditionValue.r#type = FWP_UINT32;
                cond.conditionValue.Anonymous.uint32 = FWP_CONDITION_FLAG_IS_LOOPBACK;
                add_fdpi_filter(
                    engine.0, &mut seq, layer, 100, FWP_ACTION_PERMIT,
                    "LD-FDPI FDPI Permit Loopback",
                    std::slice::from_mut(&mut cond),
                )?;
                for blob in &app_ids {
                    // Reserve slots for the trailing IPv6/DHCPv6 rules so seq never exceeds FDPI_MAX_FILTER_SEQ.
                    if seq.saturating_add(8) >= FDPI_MAX_FILTER_SEQ {
                        break;
                    }
                    let mut conds: [FWPM_FILTER_CONDITION0; 3] = std::mem::zeroed();
                    conds[0].fieldKey = FWPM_CONDITION_ALE_APP_ID;
                    conds[0].matchType = FWP_MATCH_EQUAL;
                    conds[0].conditionValue.r#type = FWP_BYTE_BLOB_TYPE;
                    conds[0].conditionValue.Anonymous.byteBlob = *blob;
                    conds[1].fieldKey = FWPM_CONDITION_IP_PROTOCOL;
                    conds[1].matchType = FWP_MATCH_EQUAL;
                    conds[1].conditionValue.r#type = FWP_UINT8;
                    conds[1].conditionValue.Anonymous.uint8 = 17;
                    conds[2].fieldKey = FWPM_CONDITION_IP_REMOTE_PORT;
                    conds[2].matchType = FWP_MATCH_EQUAL;
                    conds[2].conditionValue.r#type = FWP_UINT16;
                    conds[2].conditionValue.Anonymous.uint16 = 443;
                    add_fdpi_filter(
                        engine.0, &mut seq, layer, 50, FWP_ACTION_BLOCK,
                        "LD-FDPI Block App QUIC/443",
                        &mut conds,
                    )?;
                }
            }
            // FDPI has no IPv6 tunnel. Fail closed on physical IPv6 DNS/HTTPS,
            // but preserve local link-local/ULA and DHCPv6 traffic.
            let mut link_local = [0u8; 16];
            link_local[0] = 0xfe;
            link_local[1] = 0x80;
            add_fdpi_ipv6_prefix_permit(
                engine.0,
                &mut seq,
                60,
                link_local,
                10,
                "LD-FDPI Permit IPv6 Link-Local",
            )?;
            let mut ula = [0u8; 16];
            ula[0] = 0xfc;
            add_fdpi_ipv6_prefix_permit(
                engine.0,
                &mut seq,
                60,
                ula,
                7,
                "LD-FDPI Permit IPv6 ULA",
            )?;
            add_fdpi_port_permit(
                engine.0,
                &mut seq,
                60,
                547,
                17,
                "LD-FDPI Permit DHCPv6",
            )?;
            for port in [53u16, 443u16] {
                for proto in [6u8, 17u8] {
                    add_fdpi_port_block(
                        engine.0,
                        &mut seq,
                        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
                        40,
                        port,
                        proto,
                    )?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            let _ = FwpmTransactionAbort0(engine.0);
            for blob in app_ids {
                let mut ptr_value = blob as *mut std::ffi::c_void;
                let _ = FwpmFreeMemory0(&mut ptr_value as *mut *mut _ as *mut *mut std::ffi::c_void);
            }
            return Err(error);
        }
        let commit = FwpmTransactionCommit0(engine.0);
        if commit != ERROR_SUCCESS {
            let _ = FwpmTransactionAbort0(engine.0);
            for blob in app_ids {
                let mut ptr_value = blob as *mut std::ffi::c_void;
                let _ = FwpmFreeMemory0(&mut ptr_value as *mut *mut _ as *mut *mut std::ffi::c_void);
            }
            return Err(format!("FDPI WFP commit: 0x{commit:08X}"));
        }
        for blob in app_ids {
            let mut ptr_value = blob as *mut std::ffi::c_void;
            let _ = FwpmFreeMemory0(&mut ptr_value as *mut *mut _ as *mut *mut std::ffi::c_void);
        }
        // Keep the dynamic session handle open. Windows removes every filter
        // automatically when this process exits or the handle is closed.
        FDPI_ENGINE.store(engine.into_raw(), Ordering::SeqCst);
    }
    Ok(apps.len())
}

/// Instant (<1ms) teardown for Windows session shutdown: closing the dynamic
/// WFP session handle causes Windows to drop all dynamic filters immediately
/// without waiting for a BFE transaction lock.
pub fn close_dynamic_fdpi_session_fast() {
    let raw = FDPI_ENGINE.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = FwpmEngineClose0(raw as HANDLE);
        }
    }
}

/// Removes only the FDPI QUIC sublayer/filters, never the VPN kill-switch.
pub fn disable_fdpi_quic_block() -> Result<(), String> {
    let raw = FDPI_ENGINE.swap(0, Ordering::SeqCst);
    // A live dynamic session handle is authoritative. If it is zero (startup,
    // legacy v1.7.0 persistent filters), open a normal engine for migration
    // cleanup.
    let engine = if raw != 0 {
        EngineHandle(raw as HANDLE)
    } else {
        open_engine()?
    };
    unsafe {
        let status = FwpmTransactionBegin0(engine.0, 0);
        if status != ERROR_SUCCESS {
            return Err(format!("FDPI WFP TransactionBegin: 0x{status:08X}"));
        }
        for seq in 1..=FDPI_MAX_FILTER_SEQ {
            let _ = FwpmFilterDeleteByKey0(engine.0, &fdpi_filter_guid(seq));
        }
        let sl = FwpmSubLayerDeleteByKey0(engine.0, &FDPI_SUBLAYER_GUID);
        if sl != ERROR_SUCCESS && sl != FWP_E_SUBLAYER_NOT_FOUND {
            let _ = FwpmTransactionAbort0(engine.0);
            return Err(format!("FDPI WFP Sublayer silinemedi: 0x{sl:08X}"));
        }
        let commit = FwpmTransactionCommit0(engine.0);
        if commit != ERROR_SUCCESS {
            let _ = FwpmTransactionAbort0(engine.0);
            return Err(format!("FDPI WFP cleanup commit: 0x{commit:08X}"));
        }
    }
    Ok(())
}
