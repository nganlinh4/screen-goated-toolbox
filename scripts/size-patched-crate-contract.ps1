@(
    @{
        Name = "epaint"
        Version = "0.36.1"
        RelativeDirectory = "libs/epaint"
        ArchiveSha256 = "11863a6b2b7823010c1090ddf4706947bdda46766742def0673195cbf7ff4a73"
        PatchedTreeSha256 = "6b7401f22e7b412e4c2a0dc0b1f55ae44af7d8e32b1d6c17a236e4bc619ea275"
        Patch = "scripts/epaint-no-vello.patch"
        RequiredText = 'name = "epaint"'
        ForbiddenText = "vello_cpu"
    },
    @{
        Name = "wgpu"
        Version = "30.0.1"
        RelativeDirectory = "libs/wgpu"
        ArchiveSha256 = "527ccdf43dd5b2e8676eed9984ce00e2bbb0a1b85b70c1969dcb6cd2eb55ab9e"
        PatchedTreeSha256 = "eed2eda1b49940712758aae3ea7d444e195c3fcfadcdaf2858a6c46e636f10fa"
        Patch = "scripts/wgpu-no-default-wgsl.patch"
        RequiredText = 'features = ["portable-atomic"]'
        ForbiddenText = '"renderdoc"'
    },
    @{
        Name = "wgpu-core"
        Version = "30.0.1"
        RelativeDirectory = "libs/wgpu-core"
        ArchiveSha256 = "14c018fce9b6270aa203c2fdd56f3cce996713534bd757e4ea58c8560b121f14"
        PatchedTreeSha256 = "3e0d253190736a430e984b7194b4d3f4dec5f385a4f727454b7e518f7688ac57"
        Patch = "scripts/wgpu-core-optional-wgsl.patch"
        RequiredText = '"wgpu-hal/naga-hlsl-out"'
        ForbiddenText = ""
    }
)
