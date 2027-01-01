load("@bazel_skylib//rules:common_settings.bzl", "bool_flag", "string_flag")
load("//toolchain:apple_bundling_toolchain.bzl", "apple_bundling_toolchain")

package(default_visibility = ["//visibility:public"])

# For //tools:package_sdks, which stages the SDKs as the repository rule does,
# and the tests.
exports_files([
    "repo_tools/extract_xip.py",
    "repo_tools/link_local_xcode.py",
    "repo_tools/read_xcode_versions.py",
    "stubs/appintentsmetadataprocessor.py",
    "stubs/corefoundation.py",
    "stubs/coremlc.py",
    "stubs/coremlc_ops.json",
    "stubs/momc.py",
    "stubs/xcstringstool.py",
])

# Required by every patched rules_apple bundling rule, resource aspect and test
# rule. Those rules can only resolve to an execution platform that has an
# instance of this type registered, which is what keeps their actions -- the
# final link, actool/ibtool, plists, codesign, dSYMs, tests -- off the Linux
# executors when the build wants real Xcode tools for them.
toolchain_type(name = "apple_bundling_toolchain_type")

# The marker itself; the two toolchain() targets below are what get registered.
apple_bundling_toolchain(name = "apple_bundling_marker")

# Where Apple apps get bundled. "default" leaves the Linux instance below
# registered, so bundling follows the ordinary execution platform order.
# "macos" withdraws it, leaving macOS the only platform that can bundle while
# compiles still resolve to Linux first.
#
# This says macOS, not local. The macOS instance below constrains nothing but
# the operating system, so any macOS execution platform satisfies it: the
# machine running the build, as --config=remote_compile uses, or a macOS
# executor pool if one is available.
string_flag(
    name = "apple_bundling",
    build_setting_default = "default",
    values = [
        "default",
        "macos",
    ],
)

config_setting(
    name = "apple_bundling_default",
    flag_values = {":apple_bundling": "default"},
)

# Metal shaders compiled off a Mac (--config=relax_metal sets this beside
# RULES_APPLECROSS_RELAX_METAL): the toolchain's metal and metallib then get
# LLVM 15's tools as inputs. Off, nothing fetches LLVM 15.
bool_flag(
    name = "relax_metal",
    build_setting_default = False,
)

config_setting(
    name = "relax_metal_enabled",
    flag_values = {":relax_metal": "true"},
)

toolchain(
    name = "apple_bundling_on_macos",
    exec_compatible_with = ["@platforms//os:macos"],
    toolchain = ":apple_bundling_marker",
    toolchain_type = ":apple_bundling_toolchain_type",
)

toolchain(
    name = "apple_bundling_on_linux",
    exec_compatible_with = ["@platforms//os:linux"],
    # Withdrawn by --//toolchain:apple_bundling=macos.
    target_settings = [":apple_bundling_default"],
    toolchain = ":apple_bundling_marker",
    toolchain_type = ":apple_bundling_toolchain_type",
)

# rules_apple's Mac tools toolchain (rules_apple #3121) decides where its Apple actions run: declared here
# for the same two platforms as the bundling marker above, the Linux one withdrawn by the same flag. Named
# directly, not through an alias: Bazel builds an aliased toolchain's tools for another execution platform.
toolchain(
    name = "apple_mac_tools_on_macos",
    exec_compatible_with = ["@platforms//os:macos"],
    toolchain = "@build_bazel_rules_apple//apple/internal:mac_tools_toolchain",
    toolchain_type = "@build_bazel_rules_apple//apple:mac_tools_toolchain_type",
)

toolchain(
    name = "apple_mac_tools_on_linux",
    exec_compatible_with = ["@platforms//os:linux"],
    # Withdrawn by --//toolchain:apple_bundling=macos.
    target_settings = [":apple_bundling_default"],
    toolchain = "@build_bazel_rules_apple//apple/internal:mac_tools_toolchain",
    toolchain_type = "@build_bazel_rules_apple//apple:mac_tools_toolchain_type",
)
