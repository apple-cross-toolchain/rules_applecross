#!/bin/bash
# tools/ci.sh pr|main: rules_applecross's CI, one job each, every build reading and writing the remote
# cache (BuildBuddy's, with BUILDBUDDY_API_KEY; none without it).
#
#   pr    pre-merge, on a Linux host: the stub-SDK tests and the examples' analysis under each supported
#         Bazel (the pinned one first), then, where this change touches them, the metal-clang patches (built
#         in an ubuntu:20.04 container, as the release builds them, with check.sh), the ported tools (built
#         and tested for this host) and the download mirrors' check.
#   main  post-merge, on a Mac with Xcode (DEVELOPER_DIR): the examples with the Mac's own Xcode, all-remote,
#         and split (compiling remotely, bundling on the Mac), under each supported Bazel.
#   mirrors  the download mirrors' check alone (main's weekly run).
#
# Releases (metal-clang, ported tools) are prepared by their own dispatched workflows. A change is what
# differs from BASE (default: the merge base with origin/main; main's run: the commit before).
set -euo pipefail
mode=${1:?usage: ci.sh pr|main|mirrors}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
bazels=(9 8 10)

# (the flags themselves, not the root workspace's --config=remote_cache: tools/apple_tools and the other
# workspaces have their own .bazelrc)
cache() {
  [ -n "${BUILDBUDDY_API_KEY:-}" ] || return 0
  {
    echo 'build --bes_results_url=https://app.buildbuddy.io/invocation/'
    echo 'build --bes_backend=grpcs://app.buildbuddy.io'
    echo 'common --remote_cache=grpcs://app.buildbuddy.io'
    echo 'common --remote_cache_compression'
    echo "common --remote_header=x-buildbuddy-api-key=$BUILDBUDDY_API_KEY"
  } > ~/.bazelrc
}

# whether the change touches any of these paths (git pathspecs)
changed() {
  ! git diff --quiet "$base" HEAD -- "$@"
}

step() { echo "::group::$*"; }
end() { echo "::endgroup::"; }

stub_sdk_tests() {
  step "stub SDKs"; tools/stub-sdks.py; end
  for b in "${bazels[@]}"; do
    export USE_BAZEL_VERSION="$b.*"
    step "Bazel $b: build and check apps against stub SDKs"
    bazel test --keep_going //tests/stub_sdks/... //tests/xcode_xip/... //tests/xcstringstool/... \
      //tests/appintentsmetadataprocessor/... //tests/coremlc/... //tests/momc/... //tests/xcode_equivalence/... \
      //tests/swift_toolchain_attrs/... //tests/linux_swift/... //tests/swift_synthesize_interface/... \
      //tests/layering_check/... //tests/clang_apple_flags/... //tests/xcode_pin/... //tests/metal/...
    end
    step "Bazel $b: analyze the examples against stub SDKs"
    bazel build --nobuild --ios_multi_cpus=sim_arm64 --macos_cpus=arm64 --tvos_cpus=sim_arm64 --watchos_cpus=arm64 //examples/...
    end
  done
  unset USE_BAZEL_VERSION
}

metal_clang() {
  step "metal-clang: build in ubuntu:20.04 and check"
  mkdir -p dist
  docker run --rm -v "$root:/src" -w /src ubuntu:20.04 bash -c '
    apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ninja-build cmake xz-utils python3 g++ curl ca-certificates binutils git patch > /dev/null
    toolchain/metal_clang/build.sh dist'
  end
}

ported_tools() {
  step "ported tools: build and test"
  {
    [ -n "${BUILDBUDDY_API_KEY:-}" ] && echo 'build --modify_execution_info=CcConfigureMakeRule=+no-remote-cache'
  } >> ~/.bazelrc || true
  tools/build-ported-tools.sh dist
  (
    cd tools/apple_tools
    bazel test -c opt //...
    tool() { bazel cquery -c opt --output=files "//crates/$1" 2>/dev/null; }
    python3 ../../tests/actool_icon/actool_icon_test.py "$(tool actool)"
    python3 ../../tests/actool_catalog/actool_catalog_test.py "$(tool actool)"
    python3 ../../tests/actool_vector/actool_vector_test.py "$(tool actool)"
    python3 ../../tests/ibtool_xib/ibtool_xib_test.py "$(tool ibtool)"
    python3 ../../tests/pngcrush/pngcrush_test.py "$(tool pngcrush)"
    python3 ../../tests/metal_headers/metal_headers_test.py
    cd swiftui_macros && bazel test //...
  )
  end
}

mirrors() {
  step "download mirrors"; tools/check-download-mirrors.sh; end
}

smoke_tests() {
  : "${DEVELOPER_DIR:?main needs DEVELOPER_DIR, the Xcode to use}"
  local key=(--remote_header=x-buildbuddy-api-key="${BUILDBUDDY_API_KEY:?main needs the BuildBuddy key}")
  local xcode=(--repo_env=RULES_APPLECROSS_LOCAL_XCODE=1 --repo_env=DEVELOPER_DIR="$DEVELOPER_DIR")
  for b in "${bazels[@]}"; do
    export USE_BAZEL_VERSION="$b.*"
    step "Bazel $b: the examples with the Mac's Xcode"
    bazel build --repo_env=RULES_APPLECROSS_LOCAL_XCODE=1 --repo_env=BAZEL_NO_APPLE_CPP_TOOLCHAIN=0 \
      --ios_multi_cpus=sim_arm64 --macos_cpus=arm64 --tvos_cpus=sim_arm64 --watchos_cpus=arm64 //examples/...
    end
    # The runner's Xcode is 26.6, whose library versions the clean-room actool and coremlc don't know;
    # relax_xcode_version records 27.0's. The tvOS example's radiosity image and Core Data version hashes
    # can't be guaranteed yet (docs/clean-room/actool.md and momc.md), so its build accepts both too.
    step "Bazel $b: the examples all-remote"
    bazel build --config=remote --config=relax_xcode_version "${key[@]}" "${xcode[@]}" \
      --ios_multi_cpus=sim_arm64 --macos_cpus=arm64 --tvos_cpus=sim_arm64 --watchos_cpus=arm64 -- //examples/... -//examples/tvos/...
    bazel build --config=remote --config=relax_xcode_version --config=relax_actool_tvos_radiosity --config=relax_momc \
      "${key[@]}" "${xcode[@]}" --tvos_cpus=sim_arm64 //examples/tvos/...
    end
    # Compiling on the executors, everything rules_apple produces on the Mac. watchOS and visionOS are left
    # out (a real actool needs their simulator runtimes, which the runner image lacks); HelloWorldArchive is
    # manual (xcarchive runs /usr/bin/codesign); requiring the product toolchain on the XCFramework import
    # rules would make any consumer fail analysis.
    step "Bazel $b: the examples split"
    bazel build --config=remote_compile "${key[@]}" "${xcode[@]}" --ios_multi_cpus=sim_arm64 --macos_cpus=arm64 --tvos_cpus=sim_arm64 \
      -- //examples/... //examples/ios/HelloWorldObjC:HelloWorldArchive //examples/ios/MacOSPinnedSwift -//examples/watchos/... -//examples/visionos/...
    bazel build --nobuild --config=remote_compile "${key[@]}" "${xcode[@]}" --ios_multi_cpus=sim_arm64 //tests/xcframework_import:Probe
    end
  done
  unset USE_BAZEL_VERSION
}

case "$mode" in
  pr)
    base=${BASE:-$(git merge-base origin/main HEAD)}
    cache
    stub_sdk_tests
    if changed toolchain/metal_clang; then metal_clang; fi
    if changed tools/apple_tools tools/system_tools tools/build-ported-tools.sh tools/xcode_equivalence.py \
        tests/actool_catalog tests/actool_icon tests/actool_vector tests/ibtool_xib tests/pngcrush tests/metal_headers; then ported_tools; fi
    if changed ':(glob)**/MODULE.bazel' ':(glob)**/MODULE.bazel.lock' ':(glob)**/*.bzl' ':(glob)**/.bazelrc' ':(glob)**/.bazelversion' \
        tools/ubuntu-snapshot-mirror.cfg tools/check_download_mirrors.py tools/check-download-mirrors.sh tools/download-mirror-exclusions.txt; then mirrors; fi
    ;;
  main)
    cache
    smoke_tests
    ;;
  mirrors)
    mirrors
    ;;
  *) echo "ci.sh: unknown mode $mode" >&2; exit 2 ;;
esac
