//! Safe RAII COM apartment initialization guards (`STA` and `MTA`).

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};

/// RAII guard that balances `CoInitializeEx` with `CoUninitialize` on drop.
///
/// Only calls `CoUninitialize` when `CoInitializeEx` actually succeeded
/// (`S_OK` or `S_FALSE`), matching Microsoft's COM balancing contract.
pub struct ComGuard(bool);

impl ComGuard {
    /// Initializes an MTA apartment (best-effort; ignores `RPC_E_CHANGED_MODE`).
    pub fn mta() -> Self {
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        Self(ok)
    }

    /// Initializes an STA apartment (best-effort; ignores `RPC_E_CHANGED_MODE`).
    pub fn sta() -> Self {
        let ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        Self(ok)
    }

    /// Strictly initializes an STA apartment, returning an `io::Error` if
    /// initialization fails (e.g. thread already initialized as MTA).
    pub fn try_sta() -> std::io::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map(|()| Self(true))
            .map_err(|err| std::io::Error::other(err.to_string()))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
