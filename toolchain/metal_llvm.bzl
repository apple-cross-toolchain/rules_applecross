"""LLVM 15 for Metal shaders under relax_metal (stubs/metal.sh).

toolchains_llvm's `llvm` extension may be used by the root module only, so a
module depending on rules_applecross couldn't fetch it. This extension makes
the same repository with toolchains_llvm's `llvm` repository rule, which has
no such limit, under the name that extension gave it.

The archives are our build of LLVM 15.0.6's clang with bf16-spir.patch (a
backport of open-source clang: __bf16 as an arithmetic type on SPIR, for MSL's
bfloat; toolchain/metal_clang), released by .github/workflows/metal-clang.yml
and pinned here by toolchain/metal_clang.sha256 (that release's SHA256.txt).
Until the first release is pinned (the file is empty), upstream's 15.0.6.
"""

load("@toolchains_llvm//toolchain:rules.bzl", "llvm")

# The release the pin points at; moved with toolchain/metal_clang.sha256 by the workflow's pin job.
_RELEASE = "metal-clang-15.0.6-bf16.11"
_URL = "https://github.com/apple-cross-toolchain/rules_applecross/releases/download/{}/{}"

# toolchains_llvm's host keys, and our archives' host names (build.sh)
_HOSTS = {
    "linux-x86_64": "x86_64-linux-gnu",
    "linux-aarch64": "aarch64-linux-gnu",
    "darwin-aarch64": "arm64-apple-darwin",
}

def _metal_llvm_impl(module_ctx):
    pins = {}
    for line in module_ctx.read(Label("//toolchain:metal_clang.sha256")).splitlines():
        fields = [f for f in line.split(" ") if f]  # (sha256sum's lines: hash, two spaces, name)
        if len(fields) == 2:
            pins[fields[1]] = fields[0]
    urls, sha256, strip_prefix = {}, {}, {}
    for key, host in _HOSTS.items():
        name = "clang+llvm-15.0.6-bf16-" + host
        if name + ".tar.xz" in pins:
            urls[key] = [_URL.format(_RELEASE, name + ".tar.xz")]
            sha256[key] = pins[name + ".tar.xz"]
            strip_prefix[key] = name
    llvm(
        name = "applecross_metal_llvm_llvm",
        llvm_versions = {"": "15.0.6"},
        urls = urls,
        sha256 = sha256,
        strip_prefix = strip_prefix,
    )
    return module_ctx.extension_metadata(reproducible = True)

metal_llvm = module_extension(
    implementation = _metal_llvm_impl,
    doc = "LLVM 15's clang, opt and llvm-as, fetched only by relax_metal builds.",
)
