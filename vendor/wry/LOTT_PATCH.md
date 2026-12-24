# LoTT patch to Wry 0.55.1

This directory is the crates.io source for Wry 0.55.1 with the local changes
described below.

LoTT sets `CoreWebView2EnvironmentOptions::IsCustomCrashReportingEnabled` to
`true` before creating the WebView2 environment. In WebView2 terminology this
means the host takes responsibility for crash reporting, so Windows does not
automatically send WebView2 crash dumps to Microsoft. LoTT does not collect or
upload those dumps itself.

Remove the `[patch.crates-io]` entry and this vendored copy when upstream Wry or
Tauri exposes equivalent supported hooks and LoTT preserves all of these
protections there, including the context-menu policy below, and the WebKitGTK
change below is also available upstream.

On Linux and other WebKitGTK targets, `src/webkitgtk/mod.rs` and
`src/webkitgtk/synthetic_mouse_events.rs` use `evaluate_javascript` instead of
`run_javascript`, deprecated since WebKitGTK 2.40. The new API returns the
JavaScript value directly; evaluation callbacks retain the existing JSON
serialization and empty-string fallback. The default JavaScript world and
source URI remain unchanged. The vendored WebKitGTK dependency enables
`v2_40`, which Tauri already enables through Wry's `linux-body` feature.
Windows WebView2 code is unaffected by this change.

Microsoft reference:
<https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2environmentoptions3>

On Windows, the native context menu is filtered through
`ICoreWebView2_11::ContextMenuRequested` to retain only basic local editing
commands (undo, redo, cut, copy, paste, plain-text paste and select all).
OS online voice typing was observed in the default menu during the LoTT privacy
audit. Browser search, sharing, translation and unknown commands are also
excluded by default. The handler reads command names/kinds only; it does not read
or log selected text. Separators are cleaned up after filtering. If filtering
fails, the menu is suppressed. Runtimes without this API disable the native menu;
keyboard editing shortcuts remain available. LoTT's own local Whisper microphone
is unaffected. The pure command policy is also compiled into LoTT's unit tests.

Microsoft context-menu API:
<https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/context-menus>
