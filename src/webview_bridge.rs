//! Shared WebView2 `window.isWry` / `window.invoke` Promise IPC bridge builder.

/// Build an initialization script exposing `window.isWry = true` and a
/// collision-free monotonic-ID `window.invoke(cmd, args)` wrapper around
/// `window.ipc.postMessage` paired with `ipc-reply` `CustomEvent` responses.
pub(crate) fn build_invoke_init_script(wrap_error: bool, preamble: &str, epilogue: &str) -> String {
    let reject_expr = if wrap_error {
        "new Error(event.detail.error)"
    } else {
        "event.detail.error"
    };
    format!(
        r#"(function() {{
    const originalPostMessage = window.ipc.postMessage;
    let nextInvokeId = 0;
    window.isWry = true;
    {preamble}
    window.invoke = async (cmd, args = {{}}) => {{
        return new Promise((resolve, reject) => {{
            const id = String(++nextInvokeId);
            const handler = (event) => {{
                if (event.detail && event.detail.id === id) {{
                    window.removeEventListener('ipc-reply', handler);
                    if (event.detail.error) reject({reject_expr});
                    else resolve(event.detail.result);
                }}
            }};
            window.addEventListener('ipc-reply', handler);
            originalPostMessage(JSON.stringify({{ id, cmd, args }}));
        }});
    }};
    {epilogue}
}})();"#
    )
}

#[cfg(test)]
mod tests {
    use super::build_invoke_init_script;

    #[test]
    fn builds_monotonic_bridge_with_requested_error_shape_and_hooks() {
        let wrapped = build_invoke_init_script(true, "// pre", "// post");
        assert!(wrapped.contains("window.isWry = true;"));
        assert!(wrapped.contains("String(++nextInvokeId)"));
        assert!(!wrapped.contains("Math.random"));
        assert!(wrapped.contains("reject(new Error(event.detail.error))"));
        assert!(wrapped.find("// pre").unwrap() < wrapped.find("window.invoke").unwrap());
        assert!(wrapped.find("window.invoke").unwrap() < wrapped.find("// post").unwrap());

        let raw = build_invoke_init_script(false, "", "");
        assert!(raw.contains("reject(event.detail.error)"));
    }
}
