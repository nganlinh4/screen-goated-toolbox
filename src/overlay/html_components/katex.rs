//! Bundled KaTeX runtime, layout stylesheet, and WOFF2 font assets.

use std::sync::LazyLock;

use base64::Engine as _;

const KATEX_CSS_RAW: &str =
    include_str!("../result/scene_compositor/vendor/katex/katex-0.19.2.min.css");

const KATEX_LIB_JS: &str = concat!(
    "/*\n",
    include_str!("../result/scene_compositor/vendor/katex/KATEX-LICENSE.txt"),
    "\n*/\n",
    include_str!("../result/scene_compositor/vendor/katex/katex-0.19.2.min.js"),
);

struct FontAsset {
    file: &'static str,
    family: &'static str,
    style: &'static str,
    weight: u16,
    bytes: &'static [u8],
}

macro_rules! katex_font {
    ($file:literal, $family:literal, $style:literal, $weight:literal) => {
        FontAsset {
            file: $file,
            family: $family,
            style: $style,
            weight: $weight,
            bytes: include_bytes!(concat!(
                "../result/scene_compositor/vendor/katex/fonts/",
                $file
            )),
        }
    };
}

const KATEX_FONTS: &[FontAsset] = &[
    katex_font!("KaTeX_AMS-Regular.woff2", "KaTeX_AMS", "normal", 400),
    katex_font!(
        "KaTeX_Caligraphic-Bold.woff2",
        "KaTeX_Caligraphic",
        "normal",
        700
    ),
    katex_font!(
        "KaTeX_Caligraphic-Regular.woff2",
        "KaTeX_Caligraphic",
        "normal",
        400
    ),
    katex_font!("KaTeX_Fraktur-Bold.woff2", "KaTeX_Fraktur", "normal", 700),
    katex_font!(
        "KaTeX_Fraktur-Regular.woff2",
        "KaTeX_Fraktur",
        "normal",
        400
    ),
    katex_font!("KaTeX_Main-Bold.woff2", "KaTeX_Main", "normal", 700),
    katex_font!("KaTeX_Main-BoldItalic.woff2", "KaTeX_Main", "italic", 700),
    katex_font!("KaTeX_Main-Italic.woff2", "KaTeX_Main", "italic", 400),
    katex_font!("KaTeX_Main-Regular.woff2", "KaTeX_Main", "normal", 400),
    katex_font!("KaTeX_Math-BoldItalic.woff2", "KaTeX_Math", "italic", 700),
    katex_font!("KaTeX_Math-Italic.woff2", "KaTeX_Math", "italic", 400),
    katex_font!(
        "KaTeX_SansSerif-Bold.woff2",
        "KaTeX_SansSerif",
        "normal",
        700
    ),
    katex_font!(
        "KaTeX_SansSerif-Italic.woff2",
        "KaTeX_SansSerif",
        "italic",
        400
    ),
    katex_font!(
        "KaTeX_SansSerif-Regular.woff2",
        "KaTeX_SansSerif",
        "normal",
        400
    ),
    katex_font!("KaTeX_Script-Regular.woff2", "KaTeX_Script", "normal", 400),
    katex_font!("KaTeX_Size1-Regular.woff2", "KaTeX_Size1", "normal", 400),
    katex_font!("KaTeX_Size2-Regular.woff2", "KaTeX_Size2", "normal", 400),
    katex_font!("KaTeX_Size3-Regular.woff2", "KaTeX_Size3", "normal", 400),
    katex_font!("KaTeX_Size4-Regular.woff2", "KaTeX_Size4", "normal", 400),
    katex_font!(
        "KaTeX_Typewriter-Regular.woff2",
        "KaTeX_Typewriter",
        "normal",
        400
    ),
];

static LAYOUT_CSS: LazyLock<String> = LazyLock::new(|| {
    let mut stripped = String::with_capacity(KATEX_CSS_RAW.len());
    let mut rest = KATEX_CSS_RAW;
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
    stripped
});

static EMBEDDED_FONT_FACE_CSS: LazyLock<String> = LazyLock::new(|| {
    let mut css = String::new();
    for font in KATEX_FONTS {
        let encoded = base64::engine::general_purpose::STANDARD.encode(font.bytes);
        css.push_str(&format!(
            "@font-face{{font-display:block;font-family:{};font-style:{};font-weight:{};\
             src:url('data:font/woff2;base64,{encoded}') format('woff2')}}",
            font.family, font.style, font.weight
        ));
    }
    css
});

pub fn get_lib_js() -> &'static str {
    KATEX_LIB_JS
}

pub fn get_layout_css() -> &'static str {
    LAYOUT_CSS.as_str()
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
    EMBEDDED_FONT_FACE_CSS.as_str()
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

pub fn font_bytes(file_name: &str) -> Option<&'static [u8]> {
    KATEX_FONTS
        .iter()
        .find(|font| font.file == file_name)
        .map(|font| font.bytes)
}
