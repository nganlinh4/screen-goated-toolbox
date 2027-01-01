use naga::back::hlsl::{
    BindTarget, FragmentEntryPoint, Options, PipelineOptions, SamplerHeapBindTargets,
    SamplerIndexBufferKey, ShaderModel, Writer,
};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{ResourceBinding, ShaderStage};
use std::fs;
use std::path::{Path, PathBuf};

fn bind(space: u8, register: u32) -> BindTarget {
    BindTarget {
        space,
        register,
        ..Default::default()
    }
}

fn options(shader: ShaderKind) -> Options {
    let mut options = Options {
        shader_model: ShaderModel::V5_1,
        fake_missing_bindings: false,
        force_loop_bounding: true,
        restrict_indexing: true,
        sampler_heap_target: SamplerHeapBindTargets {
            standard_samplers: bind(0, 0),
            comparison_samplers: bind(0, 2048),
        },
        ..Default::default()
    };

    match shader {
        ShaderKind::Egui => {
            options
                .binding_map
                .insert(ResourceBinding { group: 0, binding: 0 }, bind(0, 0));
            options
                .binding_map
                .insert(ResourceBinding { group: 1, binding: 0 }, bind(0, 0));
            options.binding_map.insert(
                ResourceBinding { group: 1, binding: 1 },
                bind(255, 0),
            );
            // The second constant buffer, after the group 0 uniforms.
            options
                .binding_map
                .insert(ResourceBinding { group: 1, binding: 2 }, bind(0, 1));
            options
                .sampler_buffer_binding_map
                .insert(SamplerIndexBufferKey { group: 1 }, bind(0, 1));
        }
        ShaderKind::FullScreen => {
            options
                .binding_map
                .insert(ResourceBinding { group: 0, binding: 0 }, bind(0, 0));
            // `vertex_index` is adjusted by WGPU's first-vertex root constants.
            options.special_constants_binding = Some(bind(0, 0));
        }
    }
    options
}

#[derive(Clone, Copy)]
enum ShaderKind {
    Egui,
    /// Capture and clear. Neither has uniforms.
    FullScreen,
}

fn generate(
    source_path: &Path,
    output_path: PathBuf,
    kind: ShaderKind,
    stage: ShaderStage,
    entry_point: &str,
    fragment_entry_point: Option<&str>,
) {
    let source = fs::read_to_string(source_path).expect("read WGSL source");
    let module = naga::front::wgsl::parse_str(&source).expect("parse WGSL source");
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .expect("validate WGSL source");
    let options = options(kind);
    let pipeline_options = PipelineOptions {
        entry_point: Some((stage, entry_point.to_owned())),
    };
    let fragment = fragment_entry_point.map(|name| {
        FragmentEntryPoint::new(&module, name).expect("find linked fragment entry point")
    });
    let mut hlsl = String::new();
    let reflection = Writer::new(&mut hlsl, &options, &pipeline_options)
        .write(&module, &info, fragment.as_ref())
        .expect("generate HLSL");
    let generated_name = reflection
        .entry_point_names
        .into_iter()
        .next()
        .expect("one selected entry point")
        .unwrap_or_else(|error| panic!("translate {entry_point} to HLSL: {error}"));
    assert_eq!(generated_name, entry_point, "entry point was unexpectedly renamed");
    fs::write(output_path, fxc::compile(&hlsl, stage, entry_point)).expect("write bytecode");
}

/// Compiles as `wgpu-hal` does, but once per build instead of on every launch.
mod fxc {
    #![expect(unsafe_code)]

    use naga::ShaderStage;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::ptr::{null, null_mut};

    const D3DCOMPILE_ENABLE_STRICTNESS: u32 = 1 << 11;

    #[repr(C)]
    struct Blob {
        methods: *const BlobMethods,
    }

    #[repr(C)]
    struct BlobMethods {
        query_interface: *const c_void,
        add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut Blob) -> u32,
        buffer_pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
        buffer_size: unsafe extern "system" fn(*mut Blob) -> usize,
    }

    #[link(name = "d3dcompiler_47", kind = "raw-dylib")]
    unsafe extern "system" {
        fn D3DCompile(
            source: *const c_void,
            source_size: usize,
            source_name: *const c_char,
            defines: *const c_void,
            include: *const c_void,
            entry_point: *const c_char,
            target: *const c_char,
            flags: u32,
            effect_flags: u32,
            code: *mut *mut Blob,
            errors: *mut *mut Blob,
        ) -> i32;
    }

    pub fn compile(hlsl: &str, stage: ShaderStage, entry_point: &str) -> Vec<u8> {
        let target: &CStr = match stage {
            ShaderStage::Vertex => c"vs_5_1",
            ShaderStage::Fragment => c"ps_5_1",
            other => panic!("{other:?} shaders are not used"),
        };
        let entry_point = CString::new(entry_point).expect("entry point name");
        let (mut code, mut errors) = (null_mut(), null_mut());
        // SAFETY: every pointer is valid for the call, and D3DCompile sets both blobs.
        let status = unsafe {
            D3DCompile(
                hlsl.as_ptr().cast(),
                hlsl.len(),
                null(),
                null(),
                null(),
                entry_point.as_ptr(),
                target.as_ptr(),
                D3DCOMPILE_ENABLE_STRICTNESS,
                0,
                &mut code,
                &mut errors,
            )
        };
        let errors = take(errors);
        assert!(status >= 0, "compile HLSL: {}", String::from_utf8_lossy(&errors));
        take(code)
    }

    fn take(blob: *mut Blob) -> Vec<u8> {
        if blob.is_null() {
            return Vec::new();
        }
        // SAFETY: a blob from D3DCompile owns its buffer until this only reference is released.
        unsafe {
            let methods = &*(*blob).methods;
            let length = (methods.buffer_size)(blob);
            let bytes = std::slice::from_raw_parts((methods.buffer_pointer)(blob), length).to_vec();
            (methods.release)(blob);
            bytes
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/egui.wgsl");
    println!("cargo:rerun-if-changed=src/texture_copy.wgsl");
    println!("cargo:rerun-if-changed=src/clear.wgsl");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));

    generate(
        Path::new("src/egui.wgsl"),
        out.join("egui_vs.dxbc"),
        ShaderKind::Egui,
        ShaderStage::Vertex,
        "vs_main",
        Some("fs_main_gamma_framebuffer"),
    );
    for entry in ["fs_main_gamma_framebuffer", "fs_main_linear_framebuffer"] {
        generate(
            Path::new("src/egui.wgsl"),
            out.join(format!("{entry}.dxbc")),
            ShaderKind::Egui,
            ShaderStage::Fragment,
            entry,
            None,
        );
    }
    for (source, name) in [("src/texture_copy.wgsl", "capture"), ("src/clear.wgsl", "clear")] {
        for (stage, suffix, entry, linked) in [
            (ShaderStage::Vertex, "vs", "vs_main", Some("fs_main")),
            (ShaderStage::Fragment, "fs", "fs_main", None),
        ] {
            generate(
                Path::new(source),
                out.join(format!("{name}_{suffix}.dxbc")),
                ShaderKind::FullScreen,
                stage,
                entry,
                linked,
            );
        }
    }
}
