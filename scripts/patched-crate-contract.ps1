# Crates rebuilt under libs/ from exact crates.io bytes plus one tracked patch.
# Set PatchedTreeSha256 to PENDING to print a new hash after changing a patch.
@(
    @{
        Name = "egui-snarl"
        Version = "0.14.0"
        ArchiveSha256 = "abe22b0cf35b94f5b60878fd6d2b99beea7d40f85a9f4fbfa7d061564801f965"
        PatchedTreeSha256 = "dac6b4e997f51296e2c20cc7c42fed9d89348881e61294903804474cf6d6b0a4"
        Patch = "scripts/egui-snarl-scroll-zoom.patch"
    },
    @{
        Name = "epaint"
        Version = "0.38.1"
        ArchiveSha256 = "7e3c896059bf64a121101c8f6c2f45d067f95a8856e197f31a1b362c3e7380ba"
        PatchedTreeSha256 = "0cccacc0fd22cf0cd4851ff8cdc9d45b2a27c16e60819a7ebb68b9d591500e4f"
        Patch = "scripts/epaint-no-vello.patch"
    },
    @{
        Name = "wgpu"
        Version = "30.0.2"
        ArchiveSha256 = "146fc3d654250e6207921a66c87534c621bc886c70df83dcf466c1d66813810e"
        PatchedTreeSha256 = "f939a45a0e61d7681c1e1b7587b5f560646ce95099886348ced929d802204766"
        Patch = "scripts/wgpu-no-default-wgsl.patch"
    },
    @{
        Name = "wgpu-core"
        Version = "30.0.2"
        ArchiveSha256 = "ad661da2ee99f208c30090b585284b2ab5b8bf2358ddf2d2215592808ec62f1a"
        PatchedTreeSha256 = "415929d5aa1b53dbcb686e4b8a0386f8bf4a1dc6bf88bf5d64d997472abf50b7"
        Patch = "scripts/wgpu-core-optional-wgsl.patch"
    }
)
