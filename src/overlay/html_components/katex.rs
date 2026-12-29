//! Verified on-demand KaTeX runtime, layout stylesheet, and WOFF2 font assets
//! delivered via `crate::ui_assets`.

use std::sync::{Arc, OnceLock};

use base64::Engine as _;

struct FontMeta {
    file: &'static str,
    family: &'static str,
    style: &'static str,
    weight: u16,
}

const KATEX_FONTS: &[FontMeta] = &[
    FontMeta {
        file: "KaTeX_AMS-Regular.woff2",
        family: "KaTeX_AMS",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Caligraphic-Bold.woff2",
        family: "KaTeX_Caligraphic",
        style: "normal",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_Caligraphic-Regular.woff2",
        family: "KaTeX_Caligraphic",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Fraktur-Bold.woff2",
        family: "KaTeX_Fraktur",
        style: "normal",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_Fraktur-Regular.woff2",
        family: "KaTeX_Fraktur",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Main-Bold.woff2",
        family: "KaTeX_Main",
        style: "normal",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_Main-BoldItalic.woff2",
        family: "KaTeX_Main",
        style: "italic",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_Main-Italic.woff2",
        family: "KaTeX_Main",
        style: "italic",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Main-Regular.woff2",
        family: "KaTeX_Main",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Math-BoldItalic.woff2",
        family: "KaTeX_Math",
        style: "italic",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_Math-Italic.woff2",
        family: "KaTeX_Math",
        style: "italic",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_SansSerif-Bold.woff2",
        family: "KaTeX_SansSerif",
        style: "normal",
        weight: 700,
    },
    FontMeta {
        file: "KaTeX_SansSerif-Italic.woff2",
        family: "KaTeX_SansSerif",
        style: "italic",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_SansSerif-Regular.woff2",
        family: "KaTeX_SansSerif",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Script-Regular.woff2",
        family: "KaTeX_Script",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Size1-Regular.woff2",
        family: "KaTeX_Size1",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Size2-Regular.woff2",
        family: "KaTeX_Size2",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Size3-Regular.woff2",
        family: "KaTeX_Size3",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Size4-Regular.woff2",
        family: "KaTeX_Size4",
        style: "normal",
        weight: 400,
    },
    FontMeta {
        file: "KaTeX_Typewriter-Regular.woff2",
        family: "KaTeX_Typewriter",
        style: "normal",
        weight: 400,
    },
];

static LAYOUT_CSS: OnceLock<String> = OnceLock::new();
static EMBEDDED_FONT_FACE_CSS: OnceLock<String> = OnceLock::new();

pub fn get_lib_js() -> Arc<str> {
    crate::ui_assets::result_asset_text(crate::ui_assets::KATEX_JS_PATH)
        .unwrap_or_else(|| Arc::from(""))
}

pub fn get_layout_css() -> &'static str {
    if let Some(css) = LAYOUT_CSS.get() {
        return css.as_str();
    }
    let Some(raw) = crate::ui_assets::result_asset_text(crate::ui_assets::KATEX_CSS_PATH) else {
        return "";
    };
    let mut stripped = String::with_capacity(raw.len());
    let mut rest = raw.as_ref();
    while let Some(start) = rest.find("@font-face{") {
        stripped.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(end) = after.find('}') else {
            rest = "";
            break;
        };
        rest = &after[end + 1..];
    }
    stripped.push_str(rest);
    LAYOUT_CSS.get_or_init(|| stripped).as_str()
}

pub fn get_font_face_css(prefix: &str) -> String {
    let mut css = String::new();
    for font in KATEX_FONTS {
        css.push_str(&format!(
            "@font-face{{font-display:block;font-family:{};font-style:{};font-weight:{};\
             src:url('{prefix}{}') format('woff2')}}",
            font.family, font.style, font.weight, font.file
        ));
    }
    css
}

pub fn get_embedded_font_face_css() -> &'static str {
    if let Some(css) = EMBEDDED_FONT_FACE_CSS.get() {
        return css.as_str();
    }
    let mut css = String::new();
    for font in KATEX_FONTS {
        let Some(bytes) = font_bytes(font.file) else {
            return "";
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.as_ref());
        css.push_str(&format!(
            "@font-face{{font-display:block;font-family:{};font-style:{};font-weight:{};\
             src:url('data:font/woff2;base64,{encoded}') format('woff2')}}",
            font.family, font.style, font.weight
        ));
    }
    EMBEDDED_FONT_FACE_CSS.get_or_init(|| css).as_str()
}

pub fn get_export_init_script() -> &'static str {
    "(function(){if(typeof katex==='undefined')return;\
     var nodes=document.body.querySelectorAll('.sgt-math');\
     for(var i=0;i<nodes.length;i++){\
     var el=nodes[i];var src=el.textContent||'';\
     try{katex.render(src,el,{displayMode:el.classList.contains('sgt-math-display'),\
     output:'html',throwOnError:false,strict:false,trust:false,maxExpand:1000,maxSize:10});\
     el.dataset.sgtMathSource=src;}\
     catch(_e){el.textContent=src;}}\
     document.addEventListener('copy',function(e){\
     var sel=window.getSelection&&window.getSelection();if(!sel||!sel.rangeCount)return;\
     var r=sel.getRangeAt(0);if(r.collapsed)return;\
     var cm=function(n){var x=n&&n.nodeType===1?n:n&&n.parentElement;return x&&x.closest?x.closest('.sgt-math[data-sgt-math-source]'):null;};\
     var sm=cm(r.startContainer),em=cm(r.endContainer),txt=null;\
     if(sm&&sm===em){txt=sm.dataset.sgtMathSource||'';}\
     else{var c=r.cloneRange();if(sm)c.setStartBefore(sm);if(em)c.setEndAfter(em);\
     var f=c.cloneContents();var ms=f.querySelectorAll('.sgt-math[data-sgt-math-source]');\
     if(ms.length){for(var j=0;j<ms.length;j++){ms[j].replaceWith(document.createTextNode(ms[j].dataset.sgtMathSource||''));}txt=f.textContent||'';}}\
     if(txt!==null&&e.clipboardData){e.preventDefault();e.clipboardData.setData('text/plain',txt);}},true);})();"
}

pub fn font_bytes(file_name: &str) -> Option<Arc<[u8]>> {
    if !KATEX_FONTS.iter().any(|font| font.file == file_name) {
        return None;
    }
    crate::ui_assets::result_asset_bytes(&format!("katex/fonts/{file_name}"))
}
