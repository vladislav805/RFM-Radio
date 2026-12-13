use std::sync::atomic::{AtomicBool, Ordering};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop_signal_handler(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

extern "C" fn noop_signal_handler(_sig: libc::c_int) {}

pub fn stop_requested() -> bool {
    STOP_REQUESTED.load(Ordering::Relaxed)
}

pub fn request_stop() {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

/// Installs SIGTERM/SIGHUP handlers to stop the command loop and ignores SIGPIPE.
pub fn configure_process_lifecycle() {
    unsafe {
        let mut stop_action: libc::sigaction = std::mem::zeroed();
        stop_action.sa_sigaction = stop_signal_handler as *const () as usize;
        libc::sigemptyset(&mut stop_action.sa_mask);
        libc::sigaction(libc::SIGTERM, &stop_action, std::ptr::null_mut());
        libc::sigaction(libc::SIGHUP, &stop_action, std::ptr::null_mut());

        let mut pipe_action: libc::sigaction = std::mem::zeroed();
        pipe_action.sa_sigaction = libc::SIG_IGN;
        libc::sigemptyset(&mut pipe_action.sa_mask);
        libc::sigaction(libc::SIGPIPE, &pipe_action, std::ptr::null_mut());
    }
}

/// Installs a non-SA_RESTART SIGUSR1 handler so `pthread_kill` interrupts blocking `VIDIOC_DQBUF`.
pub fn install_event_interrupt_handler() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = noop_signal_handler as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        action.sa_flags = 0;
        libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut());
    });
}

/// Unblocks SIGUSR1 on the calling worker thread so `interrupt_thread` can wake blocking syscalls.
pub fn unblock_event_interrupt_signal() {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGUSR1);
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThreadHandle(libc::pthread_t);

unsafe impl Send for ThreadHandle {}
unsafe impl Sync for ThreadHandle {}

pub fn current_thread_handle() -> ThreadHandle {
    ThreadHandle(unsafe { libc::pthread_self() })
}

pub fn is_current_thread(handle: ThreadHandle) -> bool {
    unsafe { libc::pthread_equal(libc::pthread_self(), handle.0) != 0 }
}

pub fn interrupt_thread(handle: ThreadHandle) {
    if !is_current_thread(handle) {
        install_event_interrupt_handler();
        unsafe {
            libc::pthread_kill(handle.0, libc::SIGUSR1);
        }
    }
}

pub fn exit_immediately(code: i32) -> ! {
    unsafe { libc::_exit(code) }
}
