//! Windows: other applications' audio sessions on every active output device (FR-28.19),
//! through `IAudioSessionManager2` and each session's `ISimpleAudioVolume`. COM runs in the
//! multithreaded apartment of the worker thread, which owns every object here.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::core::{GUID, Interface, PWSTR};

use super::{Backend, Stream};

/// How long the process list (names and Mumcord's own children) is reused.
const PROCESSES_TTL: Duration = Duration::from_secs(5);

pub(super) struct Wasapi {
    enumerator: IMMDeviceEnumerator,
    /// The volume control of every session from the last listing, by stream id.
    volumes: HashMap<String, ISimpleAudioVolume>,
    processes: Option<(Instant, Processes)>,
}

#[derive(Clone, Default)]
struct Processes {
    /// Program name without `.exe`, by pid.
    names: HashMap<u32, String>,
    /// Mumcord and every process it started (its WebView2 with the watch-party video).
    own: HashSet<u32>,
}

impl Wasapi {
    pub(super) fn connect() -> Result<Self, String> {
        // SAFETY: plain COM set-up on this thread; a second call on the same thread only
        // returns S_FALSE, and the thread lives as long as every object made here.
        let enumerator = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| e.to_string())?
        };
        Ok(Self {
            enumerator,
            volumes: HashMap::new(),
            processes: None,
        })
    }

    fn processes(&mut self) -> Processes {
        match &self.processes {
            Some((at, processes)) if at.elapsed() < PROCESSES_TTL => processes.clone(),
            _ => {
                let processes = processes();
                self.processes = Some((Instant::now(), processes.clone()));
                processes
            }
        }
    }
}

impl Backend for Wasapi {
    fn streams(&mut self) -> Result<Vec<Stream>, String> {
        let processes = self.processes();
        let mut streams = Vec::new();
        let mut volumes = HashMap::new();
        // SAFETY: COM calls on interfaces created on this thread; every returned string is
        // copied and freed with CoTaskMemFree exactly once.
        unsafe {
            let devices = self
                .enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .map_err(|e| e.to_string())?;
            for d in 0..devices.GetCount().map_err(|e| e.to_string())? {
                let Ok(device) = devices.Item(d) else {
                    continue;
                };
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(sessions) = manager.GetSessionEnumerator() else {
                    continue;
                };
                for s in 0..sessions.GetCount().unwrap_or(0) {
                    let Ok(control) = sessions.GetSession(s) else {
                        continue;
                    };
                    let Ok(control) = control.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    if control.IsSystemSoundsSession() == S_OK {
                        continue;
                    }
                    let Ok(state) = control.GetState() else {
                        continue;
                    };
                    if state == AudioSessionStateExpired {
                        continue;
                    }
                    let Ok(pid) = control.GetProcessId() else {
                        continue;
                    };
                    if processes.own.contains(&pid) {
                        continue;
                    }
                    let (Some(id), Some(app_key)) = (
                        take_string(control.GetSessionInstanceIdentifier()),
                        take_string(control.GetSessionIdentifier()),
                    ) else {
                        continue;
                    };
                    let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                        continue;
                    };
                    let Ok(level) = volume.GetMasterVolume() else {
                        continue;
                    };
                    let program = processes.names.get(&pid).cloned().unwrap_or_default();
                    // Display names are often empty or an "@dll,-id" resource reference.
                    let name = take_string(control.GetDisplayName())
                        .filter(|n| !n.trim().is_empty() && !n.starts_with('@'))
                        .unwrap_or_else(|| program.clone());
                    volumes.insert(id.clone(), volume);
                    streams.push(Stream {
                        id,
                        app_key,
                        name,
                        program,
                        playing: state == AudioSessionStateActive,
                        volume: vec![f64::from(level)],
                    });
                }
            }
        }
        self.volumes = volumes;
        Ok(streams)
    }

    fn set_volume(&mut self, stream: &Stream, volume: &[f64]) -> Result<(), String> {
        let control = self.volumes.get(&stream.id).ok_or("session gone")?;
        let level = volume.first().copied().unwrap_or(1.0).clamp(0.0, 1.0);
        // SAFETY: a COM call on an interface created on this thread; the GUID outlives it.
        #[allow(clippy::cast_possible_truncation)]
        unsafe {
            control
                .SetMasterVolume(level as f32, &GUID::zeroed())
                .map_err(|e| e.to_string())
        }
    }
}

/// Copies a COM-allocated string and frees it.
fn take_string(result: windows::core::Result<PWSTR>) -> Option<String> {
    let text = result.ok()?;
    if text.is_null() {
        return None;
    }
    // SAFETY: a non-null string the callee allocated with CoTaskMemAlloc; read once, freed once.
    unsafe {
        let out = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        out
    }
}

/// Every process's name, and Mumcord's own process tree, from one ToolHelp snapshot.
fn processes() -> Processes {
    let mut names = HashMap::new();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    // SAFETY: the snapshot handle is closed once; the entry's size field is set before use.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Processes::default();
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &raw mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            let stem = match exe.len().checked_sub(4) {
                Some(cut)
                    if exe
                        .get(cut..)
                        .is_some_and(|e| e.eq_ignore_ascii_case(".exe")) =>
                {
                    exe[..cut].to_owned()
                }
                _ => exe,
            };
            names.insert(entry.th32ProcessID, stem);
            children
                .entry(entry.th32ParentProcessID)
                .or_default()
                .push(entry.th32ProcessID);
            more = Process32NextW(snapshot, &raw mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    let root = std::process::id();
    let mut own = HashSet::from([root]);
    let mut queue = vec![root];
    while let Some(pid) = queue.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            // Pid 0 is its own parent in the snapshot.
            if *child != 0 && own.insert(*child) {
                queue.push(*child);
            }
        }
    }
    Processes { names, own }
}
