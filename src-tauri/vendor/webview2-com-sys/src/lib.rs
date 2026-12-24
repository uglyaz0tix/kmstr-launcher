// Vendored copy of webview2-com-sys 0.39.1 with one change: the loader
// functions are not linked against WebView2Loader.dll at load time (which on
// the MinGW/GNU toolchain requires shipping WebView2Loader.dll next to the
// exe). Instead the DLL is embedded in the binary, unpacked to
// %LOCALAPPDATA%\net.kmstr.launcher\runtime on first use and loaded with
// LoadLibraryW; the five entry points are resolved through GetProcAddress.
// That lets the launcher ship as a single self-contained exe.

#[allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]
pub mod Microsoft {
    pub mod Web {
        pub mod WebView2 {
            pub mod Win32 {
                mod windows_core {
                    macro_rules! link_webview2 {
                        ($library:literal $abi:literal fn $name:ident($($arg:ident : $ty:ty),* $(,)?) -> $ret:ty) => {
                            #[allow(non_snake_case)]
                            unsafe fn $name($($arg: $ty),*) -> $ret {
                                let f: unsafe extern "system" fn($($ty),*) -> $ret =
                                    ::std::mem::transmute($crate::loader::symbol(concat!(stringify!($name), "\0")));
                                f($($arg),*)
                            }
                        };
                    }

                    pub(crate) use ::windows_core::*;
                    pub(crate) use link_webview2 as link;
                }

                include!("bindings.rs");
            }
        }
    }
}

pub mod declared_interfaces;

mod loader {
    use std::ffi::c_void;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    /// The WebView2 loader shipped by webview2-com-sys 0.39.1 (x64).
    const DLL_BYTES: &[u8] = include_bytes!("../WebView2Loader.dll");

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lpLibFileName: *const u16) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
    }

    fn runtime_dir() -> PathBuf {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local)
                    .join("net.kmstr.launcher")
                    .join("runtime");
            }
        }
        std::env::temp_dir().join("kmstr-launcher-runtime")
    }

    fn extract() -> PathBuf {
        let dir = runtime_dir();
        let _ = fs::create_dir_all(&dir);
        let fixed = dir.join("WebView2Loader.dll");
        if fs::read(&fixed).map(|b| b == DLL_BYTES).unwrap_or(false) {
            return fixed;
        }
        let tmp = dir.join(format!("WebView2Loader-{}.tmp", std::process::id()));
        if fs::write(&tmp, DLL_BYTES).is_ok() {
            if fs::rename(&tmp, &fixed).is_ok() {
                return fixed;
            }
            let _ = fs::remove_file(&tmp);
            // target may be locked by another running instance: use a private copy
            let alt = dir.join(format!("WebView2Loader-{}.dll", std::process::id()));
            if fs::write(&alt, DLL_BYTES).is_ok() {
                return alt;
            }
        }
        fixed
    }

    fn module() -> *mut c_void {
        static MODULE: OnceLock<usize> = OnceLock::new();
        let raw = *MODULE.get_or_init(|| {
            use std::os::windows::ffi::OsStrExt;
            let path = extract();
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if !h.is_null() {
                return h as usize;
            }
            // last resort: a DLL sitting next to the exe / on PATH
            let fallback: Vec<u16> = "WebView2Loader.dll"
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let h2 = unsafe { LoadLibraryW(fallback.as_ptr()) };
            h2 as usize
        });
        raw as *mut c_void
    }

    pub fn symbol(name: &'static str) -> *const () {
        let module = module();
        if module.is_null() {
            panic!("WebView2Loader.dll could not be loaded");
        }
        let ptr = unsafe { GetProcAddress(module, name.as_ptr()) };
        if ptr.is_null() {
            panic!(
                "WebView2Loader.dll has no symbol {}",
                name.trim_end_matches('\0')
            );
        }
        ptr as *const ()
    }
}

#[cfg(test)]
mod test {
    use windows_core::w;

    use crate::Microsoft::Web::WebView2::Win32::*;

    #[test]
    fn compare_eq() {
        let mut result = 1;
        unsafe { CompareBrowserVersions(w!("1.0.0"), w!("1.0.0"), &mut result) }.unwrap();
        assert_eq!(0, result);
    }

    #[test]
    fn compare_lt() {
        let mut result = 0;
        unsafe { CompareBrowserVersions(w!("1.0.0"), w!("1.0.1"), &mut result) }.unwrap();
        assert_eq!(-1, result);
    }

    #[test]
    fn compare_gt() {
        let mut result = 0;
        unsafe { CompareBrowserVersions(w!("1.0.1"), w!("1.0.0"), &mut result) }.unwrap();
        assert_eq!(1, result);
    }
}
