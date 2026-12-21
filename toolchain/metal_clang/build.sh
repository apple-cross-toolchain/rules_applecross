#!/bin/bash
# build.sh OUT_DIR: LLVM 15.0.6's clang with bf16-spir.patch, msl-semantics.patch, msl-bool-vectors.patch and msl-vector-conditional.patch, opt with
# llvm-mem-intrinsic-attrs.patch, llvm-gep-reassociate-inbounds.patch, llvm-air-address-space-aa.patch,
# llvm-inline-nounwind-every-call.patch, llvm-no-pow2-recurrence.patch, llvm-icmp-invert-one-use.patch,
# llvm-fmul-no-distribute.patch and llvm-keep-inf-compare.patch, and the LLVM tools rules_applecross's metal and
# metallib run (opt, llvm-as, llvm-dis), packed as OUT_DIR/clang+llvm-15.0.6-bf16-<host>.tar.xz in
# the layout of LLVM's release archives (bin/, lib/clang/15.0.6/include) so toolchains_llvm's `llvm` rule takes it.
# Needs cmake, ninja, python3 and a C++ compiler. No backends are built: metal only emits IR for spir64.
# On Linux the binaries link libstdc++ statically (no GLIBCXX/CXXABI symbols) and must need no glibc newer than GLIBC_FLOOR (2.31: Ubuntu
# 20.04, Debian 11), so build where the C library is that old (metal-clang.yml builds Linux in an ubuntu:20.04 container).
set -euo pipefail
out=$(cd "${1:?usage: build.sh OUT_DIR}" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
version=15.0.6
src_sha256=9d53ad04dc60cb7b30e810faf64c5ab8157dadef46c8766f67f286238256ff92
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) host=x86_64-linux-gnu ;;
  Linux-aarch64) host=aarch64-linux-gnu ;;
  Darwin-arm64) host=arm64-apple-darwin ;;
  *) echo "build.sh: unsupported host $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
name=clang+llvm-$version-bf16-$host
work=${WORK_DIR:-$(mktemp -d)}
cd "$work"
if [ ! -d llvm-project-$version.src ]; then
  curl -sfL -o src.tar.xz "https://github.com/llvm/llvm-project/releases/download/llvmorg-$version/llvm-project-$version.src.tar.xz"
  echo "$src_sha256  src.tar.xz" | (sha256sum -c - 2>/dev/null || shasum -a 256 -c -)
  tar xJf src.tar.xz
  (cd llvm-project-$version.src && patch -p1 < "$here/bf16-spir.patch" && patch -p1 < "$here/msl-semantics.patch" && patch -p1 < "$here/msl-bool-vectors.patch" && patch -p1 < "$here/msl-vector-conditional.patch" && patch -p1 < "$here/llvm-mem-intrinsic-attrs.patch" && patch -p1 < "$here/llvm-gep-reassociate-inbounds.patch" && patch -p1 < "$here/llvm-air-address-space-aa.patch" && patch -p1 < "$here/llvm-inline-nounwind-every-call.patch" && patch -p1 < "$here/llvm-no-pow2-recurrence.patch" && patch -p1 < "$here/llvm-icmp-invert-one-use.patch" && patch -p1 < "$here/llvm-fmul-no-distribute.patch" && patch -p1 < "$here/llvm-keep-inf-compare.patch")
fi
# deterministic: no VCS revision, source paths mapped, fixed timestamps in archives
export SOURCE_DATE_EPOCH=1670544000  # 2022-12-09, LLVM 15.0.6's release
map="-ffile-prefix-map=$work=."
extra=()
[ "$(uname -s)" = Darwin ] && extra+=(-DCMAKE_OSX_DEPLOYMENT_TARGET=12.0)
cmake -G Ninja -S llvm-project-$version.src/llvm -B build \
  -DCMAKE_BUILD_TYPE=Release -DLLVM_ENABLE_PROJECTS=clang -DLLVM_TARGETS_TO_BUILD= \
  -DLLVM_ENABLE_ASSERTIONS=OFF -DLLVM_APPEND_VC_REV=OFF \
  -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_TERMINFO=OFF -DLLVM_ENABLE_LIBXML2=OFF \
  -DLLVM_ENABLE_LIBEDIT=OFF -DLLVM_ENABLE_LIBPFM=OFF -DLLVM_ENABLE_Z3_SOLVER=OFF \
  -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_BENCHMARKS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_INCLUDE_DOCS=OFF \
  -DCLANG_ENABLE_ARCMT=OFF -DCLANG_ENABLE_STATIC_ANALYZER=OFF -DLLVM_STATIC_LINK_CXX_STDLIB=ON \
  -DCMAKE_C_FLAGS="$map" -DCMAKE_CXX_FLAGS="$map" ${extra[@]+"${extra[@]}"}
ninja -C build clang opt llvm-as llvm-dis clang-resource-headers
"$here/tests/check.sh" build/bin/clang-15
rm -rf "$name" && mkdir -p "$name/bin" "$name/lib/clang/$version"
for t in clang-15 opt llvm-as llvm-dis; do cp "build/bin/$t" "$name/bin/"; done
ln -s clang-15 "$name/bin/clang"
cp -R "build/lib/clang/$version/include" "$name/lib/clang/$version/include"
# toolchains_llvm's repository BUILD globs include/** (not allowed empty): LLVM's C API headers, as its
# release archives have them
mkdir -p "$name/include" && cp -R llvm-project-$version.src/llvm/include/llvm-c "$name/include/llvm-c"
cp llvm-project-$version.src/llvm/LICENSE.TXT "$name/LICENSE.TXT"
cp "$here/bf16-spir.patch" "$here/msl-semantics.patch" "$here/msl-bool-vectors.patch" "$here/msl-vector-conditional.patch" "$here/llvm-mem-intrinsic-attrs.patch" "$here/llvm-gep-reassociate-inbounds.patch" "$here/llvm-air-address-space-aa.patch" "$here/llvm-inline-nounwind-every-call.patch" "$here/llvm-no-pow2-recurrence.patch" "$here/llvm-icmp-invert-one-use.patch" "$here/llvm-fmul-no-distribute.patch" "$here/llvm-keep-inf-compare.patch" "$name/"
if [ "$(uname -s)" = Darwin ]; then strip -x "$name"/bin/clang-15 "$name"/bin/opt "$name"/bin/llvm-*; else strip "$name"/bin/clang-15 "$name"/bin/opt "$name"/bin/llvm-*; fi
if [ "$(uname -s)" = Linux ]; then
  floor=${GLIBC_FLOOR:-2.31}
  for t in clang-15 opt llvm-as llvm-dis; do
    need=$(objdump -T "$name/bin/$t" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/^GLIBC_//' | sort -uV | tail -1)
    if [ "$(printf '%s\n%s\n' "$need" "$floor" | sort -V | tail -1)" != "$floor" ]; then
      echo "build.sh: $t needs glibc $need, newer than $floor: build on an older system" >&2; exit 1
    fi
    if objdump -p "$name/bin/$t" | grep -q 'NEEDED.*libstdc++'; then echo "build.sh: $t links libstdc++ dynamically" >&2; exit 1; fi
    # (and no versioned libstdc++ or C++ ABI symbol slipped past the static link)
    if objdump -T "$name/bin/$t" | grep -qE 'GLIBCXX_|CXXABI_'; then echo "build.sh: $t needs GLIBCXX/CXXABI symbols" >&2; exit 1; fi
  done
fi
find "$name" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} + 2>/dev/null || find "$name" -exec touch -h -t 202212090000 {} +
tar --version 2>/dev/null | grep -q GNU && tar_opts=(--sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH") || tar_opts=()
# (macOS's bash 3.2 calls an empty array unbound under set -u)
LC_ALL=C tar ${tar_opts[@]+"${tar_opts[@]}"} -cf - "$name" | xz -9 -T1 > "$out/$name.tar.xz"
(cd "$out" && (sha256sum "$name.tar.xz" 2>/dev/null || shasum -a 256 "$name.tar.xz"))
