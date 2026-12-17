//! Windows process helpers: the process table, a chat's whole process tree, freezing it
//! (pause) and ending it.

use std::collections::HashMap;

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSuspendProcess(h: HANDLE) -> i32;
        fn NtResumeProcess(h: HANDLE) -> i32;
    }

    pub fn table() -> Vec<(u32, u32, String)> {
        let mut out = Vec::new();
        // SAFETY: plain Toolhelp enumeration with a correctly sized entry; the handle is closed.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                out.push((e.th32ProcessID, e.th32ParentProcessID, name));
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    pub fn suspend(pid: u32, on: bool) {
        // SAFETY: the handle is checked and closed; the Nt calls only take that handle.
        unsafe {
            let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
            if !h.is_null() {
                if on {
                    NtSuspendProcess(h);
                } else {
                    NtResumeProcess(h);
                }
                CloseHandle(h);
            }
        }
    }

    /// Block until the process ends (or cannot be opened).
    pub fn wait_exit(pid: u32) {
        // SAFETY: the handle is checked and closed.
        unsafe {
            let h = OpenProcess(SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return;
            }
            WaitForSingleObject(h, u32::MAX);
            CloseHandle(h);
        }
    }

    pub fn alive(pid: u32) -> bool {
        // SAFETY: the handle is checked and closed.
        unsafe {
            let h = OpenProcess(SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return false;
            }
            let r = WaitForSingleObject(h, 0);
            CloseHandle(h);
            r == 0x102
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn table() -> Vec<(u32, u32, String)> {
        Vec::new()
    }
    pub fn suspend(_: u32, _: bool) {}
    pub fn wait_exit(_: u32) {}
    pub fn alive(_: u32) -> bool {
        false
    }
}

pub use sys::{alive, suspend, wait_exit};

/// pid -> (parent pid, lower-case image name)
pub fn table() -> HashMap<u32, (u32, String)> {
    sys::table().into_iter().map(|(p, pp, n)| (p, (pp, n))).collect()
}

/// `root` and everything below it, parents first.
pub fn tree(root: u32) -> Vec<u32> {
    let t = table();
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, (ppid, _)) in &t {
        if pid != ppid {
            kids.entry(*ppid).or_default().push(*pid);
        }
    }
    let (mut out, mut todo) = (Vec::new(), vec![root]);
    while let Some(p) = todo.pop() {
        if out.contains(&p) {
            continue;
        }
        out.push(p);
        todo.extend(kids.get(&p).into_iter().flatten());
    }
    out
}

pub fn no_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = cmd;
}

/// End a process and everything it started.
pub async fn kill_tree(pid: u32) {
    let mut cmd = tokio::process::Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    no_window(&mut cmd);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.status()).await;
}

/// End these processes one by one.
pub async fn kill_pids(pids: &[u32]) {
    for pid in pids {
        let mut cmd = tokio::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/F"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        no_window(&mut cmd);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.status()).await;
    }
}
