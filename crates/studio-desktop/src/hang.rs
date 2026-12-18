//! When the window freezes, where is it stuck? The freeze watch pauses the UI thread for a moment,
//! walks its call stack and writes the function names (and lines, with a symbol build) to the log.

#[cfg(all(windows, target_arch = "x86_64"))]
mod imp {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::Debug::*;
    use windows::Win32::System::Threading::*;

    static UI_THREAD: AtomicU32 = AtomicU32::new(0);

    /// Call once on the UI thread.
    pub fn mark_ui_thread() {
        UI_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    }

    /// The UI thread's stack, one function per line ("" when it cannot be read).
    pub fn ui_stack() -> String {
        let tid = UI_THREAD.load(Ordering::SeqCst);
        if tid == 0 {
            return String::new();
        }
        let Ok(th) = (unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, false, tid) }) else { return String::new() };
        let pcs = unsafe { walk(th) };
        unsafe {
            let _ = CloseHandle(th);
        }
        names(&pcs)
    }

    /// Pause the thread, unwind its stack from its registers, let it go again.
    unsafe fn walk(th: HANDLE) -> Vec<u64> {
        let mut pcs = Vec::new();
        if unsafe { SuspendThread(th) } == u32::MAX {
            return pcs;
        }
        let mut ctx = CONTEXT { ContextFlags: CONTEXT_FULL_AMD64, ..Default::default() };
        if unsafe { GetThreadContext(th, &mut ctx) }.is_ok() {
            for _ in 0..48 {
                let pc = ctx.Rip;
                if pc == 0 {
                    break;
                }
                pcs.push(pc);
                let mut base = 0u64;
                let f = unsafe { RtlLookupFunctionEntry(pc, &mut base, None) };
                if f.is_null() {
                    // a leaf function: the return address is on top of the stack
                    if ctx.Rsp == 0 {
                        break;
                    }
                    ctx.Rip = unsafe { *(ctx.Rsp as *const u64) };
                    ctx.Rsp += 8;
                } else {
                    let mut data = std::ptr::null_mut();
                    let mut frame = 0u64;
                    unsafe {
                        let _ = RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, pc, f, &mut ctx, &mut data, &mut frame, None);
                    }
                }
            }
        }
        unsafe {
            ResumeThread(th);
        }
        pcs
    }

    fn names(pcs: &[u64]) -> String {
        let proc = unsafe { GetCurrentProcess() };
        unsafe {
            SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES);
            let _ = SymInitializeW(proc, windows::core::PCWSTR::null(), true);
        }
        let mut out = String::new();
        for &pc in pcs {
            // room for SYMBOL_INFOW and a 256-character name after it
            let mut buf = vec![0u64; (std::mem::size_of::<SYMBOL_INFOW>() + 512) / 8 + 1];
            let info = buf.as_mut_ptr() as *mut SYMBOL_INFOW;
            unsafe {
                (*info).SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
                (*info).MaxNameLen = 255;
            }
            let mut disp = 0u64;
            // the GNU build has no PDB: give the offset in the exe, for addr2line
            let base = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(windows::core::PCWSTR::null()) }.map(|h| h.0 as u64).unwrap_or(0);
            let rel = if base > 0 && pc > base && pc - base < 0x1000_0000 { format!("exe+0x{:x} ", pc - base) } else { String::new() };
            let name = if unsafe { SymFromAddrW(proc, pc, Some(&mut disp), info) }.is_ok() {
                let n = unsafe { (*info).NameLen as usize }.min(255);
                let s = unsafe { std::slice::from_raw_parts((*info).Name.as_ptr(), n) };
                String::from_utf16_lossy(s)
            } else {
                format!("0x{pc:x}")
            };
            let mut line = IMAGEHLP_LINEW64 { SizeOfStruct: std::mem::size_of::<IMAGEHLP_LINEW64>() as u32, ..Default::default() };
            let mut d32 = 0u32;
            let at = if unsafe { SymGetLineFromAddrW64(proc, pc, &mut d32, &mut line) }.is_ok() {
                let file = unsafe { line.FileName.to_string() }.unwrap_or_default();
                let short = file.rsplit(['\\', '/']).take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
                format!("  ({short}:{})", line.LineNumber)
            } else {
                String::new()
            };
            out.push_str(&format!("    {rel}{name}{at}\n"));
        }
        out
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub use imp::{mark_ui_thread, ui_stack};

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn mark_ui_thread() {}
#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn ui_stack() -> String {
    String::new()
}
