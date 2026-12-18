//! System network state: whether the computer is online (used before falling
//! back to a connectivity probe) and whether the connection is metered (for
//! automatic updates). Linux caches the desktop portal's `NetworkMonitor` and
//! reacts to its `changed` signal; Windows reads `GetNetworkConnectivityHint`;
//! macOS queries `SCNetworkReachability` for local default-route reachability.

/// `Some(true)` on a metered connection, `None` when the system can't tell.
pub(crate) async fn is_metered() -> Option<bool> {
    let answer = tokio::time::timeout(std::time::Duration::from_secs(3), ask_metered());
    answer.await.ok().flatten()
}

/// `Some(true)` when the OS reports internet availability, `Some(false)` when
/// offline, or `None` when the OS cannot report connectivity so callers may
/// fall back to an explicit probe.
pub(crate) async fn is_online() -> Option<bool> {
    let answer = tokio::time::timeout(std::time::Duration::from_secs(3), ask_online());
    answer.await.ok().flatten()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::Arc;

    use ashpd::desktop::network_monitor::NetworkMonitor;
    use futures::StreamExt as _;
    use parking_lot::RwLock;
    use tokio::sync::OnceCell;

    #[derive(Default)]
    struct CachedState {
        available: Option<bool>,
        metered: Option<bool>,
        signal_active: bool,
    }

    struct CachedMonitor {
        monitor: Arc<NetworkMonitor>,
        state: Arc<RwLock<CachedState>>,
    }

    static MONITOR: OnceCell<CachedMonitor> = OnceCell::const_new();

    impl CachedMonitor {
        async fn init() -> Result<Self, ashpd::Error> {
            let monitor = Arc::new(NetworkMonitor::new().await?);
            let available = monitor.is_available().await.ok();
            let metered = monitor.is_metered().await.ok();
            let state = Arc::new(RwLock::new(CachedState {
                available,
                metered,
                signal_active: false,
            }));

            let mon = Arc::clone(&monitor);
            let st = Arc::clone(&state);
            irori_core::task::spawn(async move {
                if let Ok(mut changes) = mon.receive_changed().await {
                    let available = mon.is_available().await.ok();
                    let metered = mon.is_metered().await.ok();
                    {
                        let mut guard = st.write();
                        guard.available = available;
                        guard.metered = metered;
                        guard.signal_active = true;
                    }
                    while changes.next().await.is_some() {
                        let available = mon.is_available().await.ok();
                        let metered = mon.is_metered().await.ok();
                        let mut guard = st.write();
                        guard.available = available;
                        guard.metered = metered;
                    }
                    st.write().signal_active = false;
                }
            });

            Ok(Self { monitor, state })
        }
    }

    async fn monitor() -> Option<&'static CachedMonitor> {
        MONITOR.get_or_try_init(CachedMonitor::init).await.ok()
    }

    pub(super) async fn ask_metered() -> Option<bool> {
        let cached = monitor().await?;
        {
            let guard = cached.state.read();
            if guard.signal_active
                && let Some(metered) = guard.metered
            {
                return Some(metered);
            }
        }
        let metered = cached.monitor.is_metered().await.ok();
        cached.state.write().metered = metered;
        metered
    }

    pub(super) async fn ask_online() -> Option<bool> {
        let cached = monitor().await?;
        {
            let guard = cached.state.read();
            if guard.signal_active
                && let Some(available) = guard.available
            {
                return Some(available);
            }
        }
        let available = cached.monitor.is_available().await.ok();
        cached.state.write().available = available;
        available
    }
}

#[cfg(target_os = "linux")]
async fn ask_metered() -> Option<bool> {
    linux::ask_metered().await
}

#[cfg(target_os = "linux")]
async fn ask_online() -> Option<bool> {
    linux::ask_online().await
}

#[cfg(windows)]
fn connectivity_hint()
-> Option<windows_sys::Win32::Networking::WinSock::NL_NETWORK_CONNECTIVITY_HINT> {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::Networking::WinSock::NL_NETWORK_CONNECTIVITY_HINT;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type GetHint = unsafe extern "system" fn(*mut NL_NETWORK_CONNECTIVITY_HINT) -> u32;

    static GET_HINT: OnceLock<Option<GetHint>> = OnceLock::new();
    let get_hint = (*GET_HINT.get_or_init(|| {
        // Looked up once at run time: the call arrived with Windows 10 2004,
        // and an import of it would stop Irori from starting on older systems.
        let library: Vec<u16> = "iphlpapi.dll\0".encode_utf16().collect();
        // SAFETY: `library` is a NUL-terminated wide string that outlives the call.
        #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
        let module = unsafe { LoadLibraryW(library.as_ptr()) };
        if module.is_null() {
            return None;
        }
        #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
        // SAFETY: `module` is a live loaded library and the export name is NUL-terminated.
        let Some(symbol) =
            (unsafe { GetProcAddress(module, c"GetNetworkConnectivityHint".as_ptr().cast()) })
        else {
            // SAFETY: `module` was returned by `LoadLibraryW` above and is not kept.
            #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
            unsafe {
                FreeLibrary(module);
            }
            return None;
        };
        // Keep `module` loaded once for the lifetime of the process so the cached
        // function pointer remains valid without leaking refcounts on every call.
        // SAFETY: the export has this signature, from its Windows SDK declaration.
        #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
        let get_hint: GetHint = unsafe { std::mem::transmute(symbol) };
        Some(get_hint)
    }))?;

    // SAFETY: an all-zero hint is a valid value of this plain C struct.
    #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
    let mut hint: NL_NETWORK_CONNECTIVITY_HINT = unsafe { std::mem::zeroed() };
    // SAFETY: `hint` is a live, writable struct of the type the call fills in.
    #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
    if unsafe { get_hint(&mut hint) } != 0 {
        return None;
    }
    Some(hint)
}

#[cfg(windows)]
async fn ask_metered() -> Option<bool> {
    use windows_sys::Win32::Networking::WinSock::{
        NetworkConnectivityCostHintFixed, NetworkConnectivityCostHintUnrestricted,
        NetworkConnectivityCostHintVariable,
    };
    let cost = connectivity_hint()?.ConnectivityCost;
    if cost == NetworkConnectivityCostHintFixed || cost == NetworkConnectivityCostHintVariable {
        Some(true)
    } else if cost == NetworkConnectivityCostHintUnrestricted {
        Some(false)
    } else {
        None
    }
}

#[cfg(windows)]
async fn ask_online() -> Option<bool> {
    use windows_sys::Win32::Networking::WinSock::{
        NetworkConnectivityLevelHintConstrainedInternetAccess,
        NetworkConnectivityLevelHintInternetAccess, NetworkConnectivityLevelHintLocalAccess,
        NetworkConnectivityLevelHintNone,
    };
    let level = connectivity_hint()?.ConnectivityLevel;
    if level == NetworkConnectivityLevelHintInternetAccess
        || level == NetworkConnectivityLevelHintConstrainedInternetAccess
    {
        Some(true)
    } else if level == NetworkConnectivityLevelHintNone
        || level == NetworkConnectivityLevelHintLocalAccess
    {
        Some(false)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    const AF_INET: u8 = 2;
    const REACHABLE: u32 = 1 << 1;
    const CONNECTION_REQUIRED: u32 = 1 << 2;
    const CONNECTION_ON_TRAFFIC: u32 = 1 << 3;
    const INTERVENTION_REQUIRED: u32 = 1 << 4;
    const CONNECTION_ON_DEMAND: u32 = 1 << 5;

    #[repr(C)]
    struct SockAddrIn {
        sin_len: u8,
        sin_family: u8,
        sin_port: u16,
        sin_addr: u32,
        sin_zero: [u8; 8],
    }

    #[link(name = "SystemConfiguration", kind = "framework")]
    #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
    unsafe extern "C" {
        fn SCNetworkReachabilityCreateWithAddress(
            allocator: *const c_void,
            address: *const SockAddrIn,
        ) -> *const c_void;
        fn SCNetworkReachabilityGetFlags(target: *const c_void, flags: *mut u32) -> u8;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }

    struct ReachabilityRef(*const c_void);

    impl Drop for ReachabilityRef {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was returned by `SCNetworkReachabilityCreateWithAddress`
                // and is released once on drop.
                #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
                unsafe {
                    CFRelease(self.0);
                }
            }
        }
    }

    /// Queries the local routing table for default-route reachability without
    /// sending any network traffic or DNS packets.
    pub(super) fn default_route_reachable() -> Option<bool> {
        let zero = SockAddrIn {
            sin_len: std::mem::size_of::<SockAddrIn>() as u8,
            sin_family: AF_INET,
            sin_port: 0,
            sin_addr: 0,
            sin_zero: [0; 8],
        };
        // SAFETY: `zero` is a valid IPv4 `sockaddr_in` for `0.0.0.0`, and a null
        // allocator selects the default CoreFoundation allocator.
        #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
        let raw = unsafe { SCNetworkReachabilityCreateWithAddress(std::ptr::null(), &zero) };
        if raw.is_null() {
            return None;
        }
        let target = ReachabilityRef(raw);
        let mut flags: u32 = 0;
        // SAFETY: `target.0` is a live `SCNetworkReachabilityRef` and `flags` is writable.
        #[expect(unsafe_code, reason = "OS network connectivity probe FFI")]
        let ok = unsafe { SCNetworkReachabilityGetFlags(target.0, &mut flags) } != 0;
        if !ok {
            return None;
        }
        let reachable = (flags & REACHABLE) != 0;
        let connection_required = (flags & CONNECTION_REQUIRED) != 0;
        let auto_connect = (flags & (CONNECTION_ON_DEMAND | CONNECTION_ON_TRAFFIC)) != 0
            && (flags & INTERVENTION_REQUIRED) == 0;
        Some(reachable && (!connection_required || auto_connect))
    }
}

#[cfg(target_os = "macos")]
async fn ask_metered() -> Option<bool> {
    None
}

#[cfg(target_os = "macos")]
async fn ask_online() -> Option<bool> {
    macos::default_route_reachable()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
async fn ask_metered() -> Option<bool> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
async fn ask_online() -> Option<bool> {
    None
}
