fn main() {
    // The upstream build script copies the WebView2Loader import/static libs
    // for the linker. This vendored copy does not link against them: the
    // loader DLL is embedded with include_bytes! and loaded at runtime.
}
