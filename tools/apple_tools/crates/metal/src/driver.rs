//! `metal -c`: MSL -> an AIR module with clang, opt and llvm-as from LLVM 15
//! (the last release with typed pointers, which AIR uses).
//!
//! 1. Preprocess with our metal_stdlib (macros may spell types and attributes).
//! 2. Rewrite what clang can't take as C++ (crate::rewrite).
//! 3. Read signatures, structs and typedefs from clang's AST dump.
//! 4. Append extern "C" entry points with AIR's signatures (crate::entry).
//! 5. Compile flat (no address spaces) to IR; fix calling conventions, function
//!    constants and samplers; inline what Xcode's frontend has no call for;
//!    one opt -O2 in Xcode's order, split before its inliner's walk: the module
//!    simplification (the stdlib always-inlined, address spaces inferred), then
//!    AIR's conversions and address-space-dependent calls resolved, then the
//!    rest, after which the alias scopes are written as Xcode's.
//! 6. Add the AIR metadata (crate::air) and write bitcode with llvm-as.

use crate::air::{to_air, Inputs};
use crate::intrinsics;
use crate::entry::entry_points;
use crate::rewrite::rewrite;
use crate::target::Target;
use crate::types::{record_layouts, Types};
use crate::{ast, ir};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A tool's output as text, without a second copy where it's UTF-8 (clang's JSON AST of an MLX
/// source is hundreds of megabytes).
fn utf8(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Our MSL headers, written to a private directory for each run.
const HEADERS: &[(&str, &str)] = &[
    ("metal_stdlib", include_str!("../include/metal_stdlib")),
    ("__metal_math.h", include_str!("../include/__metal_math.h")),
    ("__metal_textures.h", include_str!("../include/__metal_textures.h")),
    ("__metal_simd.h", include_str!("../include/__metal_simd.h")),
    ("__metal_packed.h", include_str!("../include/__metal_packed.h")),
    ("TargetConditionals.h", include_str!("../include/TargetConditionals.h")),
    ("simd/simd.h", include_str!("../include/simd/simd.h")),
];
/// MSL's other standard header names: all of it is in metal_stdlib.
const ALIASES: &[&str] = &[
    "metal_integer", "metal_common", "metal_math", "metal_texture", "metal_graphics", "metal_geometric", "metal_relational",
    "metal_atomic", "metal_compute", "metal_matrix", "metal_simdgroup", "metal_types", "metal_pack", "metal_numeric",
    "metal_quadgroup", "metal_simdgroup_matrix", "metal_logging",
];

pub struct Options {
    pub target: Target,
    pub source: PathBuf,
    pub includes: Vec<String>,
    pub defines: Vec<String>,
    pub llvm_bin: PathBuf,
    /// Keep intermediate files next to the output (debugging).
    pub keep: Option<PathBuf>,
}

pub struct Output {
    /// The AIR module as text.
    pub ir: String,
    /// Wrapped bitcode (the .air file).
    pub air: Vec<u8>,
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch() -> Result<Scratch, String> {
    let base = std::env::temp_dir();
    for k in 0..1000 {
        let p = base.join(format!("metal-{}-{}", std::process::id(), k));
        if std::fs::create_dir(&p).is_ok() {
            return Ok(Scratch(p));
        }
    }
    Err("can't make a temporary directory".into())
}

fn run(cmd: &mut Command) -> Result<std::process::Output, String> {
    let out = cmd.output().map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if !out.status.success() {
        return Err(format!("{:?} failed:\n{}", cmd.get_program(), String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out)
}

fn tool(o: &Options, name: &str) -> PathBuf {
    o.llvm_bin.join(name)
}

/// LLVM 15's -O2, spelled out: named so, speculative-execution runs on every
/// target, as on Xcode's (whose GPU target has divergent branches); without
/// vector-combine, whose scalar-to-vector folds Xcode's LLVM doesn't make.
/// O2 in two at the module boundary before its CGSCC part: the module simplification (with the
/// early always-inline), then the inliner's walk, the one attribute inference, and the rest.
static O2: std::sync::LazyLock<(String, String)> = std::sync::LazyLock::new(|| {
    let p = include_str!("../data/o2_pipeline.txt").trim();
    let at = p.find(",require<globals-aa>,").expect("O2's CGSCC part");
    (format!("-passes={}", &p[..at]), format!("-passes={}", &p[at + 1..]))
});

pub fn compile(o: &Options) -> Result<Output, String> {
    let tmp = scratch()?;
    let inc = tmp.0.join("include");
    std::fs::create_dir_all(inc.join("simd")).map_err(|e| e.to_string())?;
    for (name, text) in HEADERS {
        std::fs::write(inc.join(name), text).map_err(|e| e.to_string())?;
    }
    for name in ALIASES {
        std::fs::write(inc.join(name), "#pragma once\n#include <metal_stdlib>\n").map_err(|e| e.to_string())?;
    }
    let (air, lang) = o.target.versions();
    let src_dir = o.source.parent().map(Path::to_path_buf).unwrap_or_default();
    let clang = tool(o, "clang");
    let preprocess = |ast_mode: bool, mangle: bool| -> Result<crate::rewrite::Rewritten, String> {
        let mut c = Command::new(&clang);
        // Macros in pragma arguments (`#pragma unroll (MIN(DK8/2, 4*NSG))`) expanded,
        // as the one compile Xcode does expands them: -E leaves them as written
        // unless -fms-extensions, whose only other predefines are the two undone here
        c.args(["-E", "-x", "c++", "-std=c++17", "-target", "spir64", "-ffast-math", "-nostdinc++", "-fms-extensions", "-U_WCHAR_T_DEFINED", "-U_NATIVE_WCHAR_T_DEFINED", "-I"]).arg(&inc).args(["-include", "metal_stdlib", "-I"]).arg(&src_dir);
        c.arg(format!("-D__METAL_VERSION__={}", lang.0 * 100 + lang.1 * 10));
        // the AIR version, for lowerings that changed with it (texture reads)
        c.arg(format!("-D__MSL_AIR_MINOR={}", air.1));
        match o.target.os.as_str() {
            "macosx" => {
                c.arg("-D__METAL_MACOS__").arg("-D__MSL_TARGET_MACOS");
            }
            "ios" => {
                c.arg("-D__METAL_IOS__").arg("-D__MSL_TARGET_IOS");
            }
            "tvos" => {
                c.arg("-D__MSL_TARGET_TVOS");
            }
            _ => {
                c.arg("-D__MSL_TARGET_XROS");
            }
        }
        if o.target.simulator {
            c.arg("-D__MSL_TARGET_SIMULATOR");
        }
        if ast_mode {
            c.arg("-D__MSL_AST");
        }
        if mangle {
            c.arg("-D__MSL_MANGLE");
        }
        c.args(&o.includes).args(&o.defines).arg(&o.source);
        let text = String::from_utf8_lossy(&run(&mut c)?.stdout).to_string();
        rewrite(&text, ast_mode, mangle, air)
    };
    // -fmsl-semantics: our clang's MSL rules (toolchain/metal_clang/msl-semantics.patch): a braced list as a
    // vector argument, explicit half <-> bfloat casts
    let base = |c: &mut Command| {
        c.args(["-x", "c++", "-std=c++17", "-target", "spir64", "-ffast-math", "-fno-builtin", "-fno-exceptions", "-Wno-unknown-attributes", "-nostdinc++", "-fdeclspec", "-Xclang", "-fmsl-semantics"]);
    };
    // The AST pass (address spaces as attributes; its errors are address-space
    // checks codegen doesn't have, so they don't stop us).
    let ast_src = preprocess(true, false)?;
    // named as the source, which names its static initializer (_GLOBAL__sub_I_<file>)
    let cpp_name = o.source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or("source.metal".into());
    let cpp = tmp.0.join(&cpp_name);
    std::fs::write(&cpp, &ast_src.code).map_err(|e| e.to_string())?;
    if let Some(k) = &o.keep {
        // the rewritten source, kept before clang sees it
        let _ = std::fs::create_dir_all(k);
        let _ = std::fs::copy(&cpp, k.join(format!("{cpp_name}.cpp")));
    }
    let mut c = Command::new(&clang);
    base(&mut c);
    // (every error: a fatal "too many errors" would leave the rest of the file unread)
    c.args(["-fsyntax-only", "-ferror-limit=0", "-Xclang", "-ast-dump", "-fno-color-diagnostics"]).arg(&cpp);
    let dump = c.output().map_err(|e| e.to_string())?;
    let mut program = ast::program(&utf8(dump.stdout), &ast_src.instances);
    if !program.unresolved.is_empty() {
        let errors: Vec<String> = String::from_utf8_lossy(&dump.stderr).lines().filter(|l| l.contains("error:")).take(3).map(str::to_string).collect();
        return Err(format!("[[host_name]] instances whose specialization didn't resolve: {}\n{}", program.unresolved.join(", "), errors.join("\n")));
    }
    ast::implicit_resources(&mut program);
    // functions' names with their parameters' address spaces (for Xcode's mangled names)
    let json_decls = |path: &Path| -> Result<Vec<(String, String, String)>, String> {
        let mut c = Command::new(&clang);
        base(&mut c);
        c.args(["-fsyntax-only", "-ferror-limit=0", "-Xclang", "-ast-dump=json"]).arg(path);
        // (read as clang writes it: whole, an MLX source's AST came to gigabytes here)
        let mut child = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let decls = crate::mangle::decls_from(child.stdout.take().unwrap()).map_err(|e| e.to_string())?;
        child.wait().map_err(|e| e.to_string())?;
        Ok(decls)
    };
    // Xcode's names: from the source with const constant too, and explicit thread marked
    let mangle_src = preprocess(true, true)?;
    std::fs::write(&cpp, &mangle_src.code).map_err(|e| e.to_string())?;
    let spaced = json_decls(&cpp)?;
    let generic = crate::mangle::generic_params(&spaced);
    // Codegen
    let code = preprocess(false, false)?;
    let mut types = Types { program: &program, layouts: Default::default() };
    std::fs::write(&cpp, format!("{}\n{}", code.code, entry_points(&types, &program))).map_err(|e| e.to_string())?;
    let flat: Vec<(String, String)> = json_decls(&cpp)?.into_iter().map(|(n, m, _)| (n, m)).collect();
    let user = crate::mangle::user_functions(&spaced, &flat);
    let collapsed = crate::mangle::collapsed_instances(&spaced, &flat);
    let mut renames: std::collections::HashMap<String, String> = user.iter().map(|(k, v)| (k.clone(), v.name.clone())).collect();
    let ll0 = tmp.0.join("out.0.ll");
    let mut c = Command::new(&clang);
    base(&mut c);
    // -fpreserve-vec3-type: store 3-vectors as 3 elements, as Xcode does (the 4th lane is padding)
    // value names kept: a conversion to bool (%tobool) is told from a comparison by its name
    c.args(["-O2", "-Xclang", "-disable-llvm-passes", "-Xclang", "-no-opaque-pointers", "-Xclang", "-fpreserve-vec3-type", "-Xclang", "-fconvergent-functions", "-fno-discard-value-names", "-S", "-emit-llvm", "-o"])
        .arg(&ll0)
        .args(["-Xclang", "-fdump-record-layouts"])
        .arg(&cpp);
    let out = run(&mut c)?;
    types.layouts = record_layouts(&String::from_utf8_lossy(&out.stdout));
    let named = tmp.0.join("out.0n.ll");
    run(Command::new(tool(o, "opt")).args(["-passes=instnamer", "-S", "-o"]).arg(&named).arg(&ll0))?;
    // AIR's data layout from the start: Xcode's optimiser works with its native integer widths
    let mut text = regex::Regex::new(r#"target datalayout = ".*""#).unwrap().replace(&std::fs::read_to_string(&named).map_err(|e| e.to_string())?, format!("target datalayout = \"{}\"", crate::air::DATALAYOUT).as_str()).to_string();
    // the stage functions are `used` so that the front end emits them where they stand (as
    // Xcode's emits the entry points), not after the file: what they call is declared in
    // Xcode's order; the list itself goes
    // and the C calling convention, Xcode's, from the start: GlobalOpt makes an internal function
    // called only directly fastcc, as Xcode's has it (probes/p48 helper_ni), only from C
    text = regex::Regex::new(r"(?m)^@llvm\.(?:compiler\.)?used = .*\n").unwrap().replace_all(&text, "").replace("spir_func ", "");
    // bfloat: Xcode's TBAA name, half<->bfloat conversions as AIR's, and never the old stand-in
    text = crate::bfloat::lower(&text)?;
    // (one pass at a time, each input dropped as its output is made: nested, every intermediate
    // module stayed alive to the statement's end)
    text = ir::shift_masks(&text);
    text = ir::threadgroup_statics(&text)?;
    text = ir::vector_compares_as_bools(&text);
    text = ir::constant_inits(&text);
    text = ir::renumber_types(&text);
    text = ir::field_address_spaces(&text, &program, &types.layouts);
    text = ir::local_pointer_arrays(&text, &program.pointer_arrays);
    text = ir::direct_struct_returns(&text, &types, &program.functions)?;
    text = ir::fp_markers(&text);
    text = ir::direct_returns(&text);
    let (t, constants) = ir::function_constants(&text);
    text = t;
    text = ir::fc_predicates(&text);
    text = ir::order_constants(&text, &code.constants.iter().map(|c| c.name.clone()).collect::<Vec<_>>());
    text = ir::samplers(&text, &code.samplers, air);
    let entries: Vec<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    // the user's functions as Xcode calls them (their stage functions are inlined into the entry points)
    let stages = crate::abi::stage_functions(&text, &entries);
    ir::threadgroup_outside_stages(&text, &stages)?;
    // their statics (threadgroup variables) named in a function that isn't static, as Xcode's
    text = crate::mangle::kernel_statics(&text, &stages);
    // each entry point's own layers (our noalias copy, the user's stage function), for telling inlined calls
    // `constant` matrix globals Xcode initialises at run time, and the entry points whose stage functions read them
    let matrix_globals: Vec<String> = regex::Regex::new(r#"(?m)^@([\w.$]+) = internal (?:unnamed_addr )?(?:addrspace\(2\) )?(?:global|constant) %"struct\.metal::matrix(?:\.\d+)?""#).unwrap().captures_iter(&text).map(|c| c[1].to_string()).collect();
    let matrix_text = text.clone();
    let mut home: std::collections::HashMap<String, String> = Default::default();
    for (e, each) in entries.iter().zip(crate::abi::stage_functions_each(&text, &entries)) {
        for s in each {
            home.entry(s).or_insert_with(|| e.clone());
        }
    }
    // builtins the user's stage functions call directly (`__metal_cos(x, m)`), by entry point, in module order
    let direct: Vec<(String, String)> = {
        let mut d: Vec<(String, String)> = Vec::new();
        for (s, e) in crate::text::functions(&matrix_text) {
            let body = &matrix_text[s..e];
            let Some(name) = regex::Regex::new(r#"^define [^@\n]*@("?[\w.$]+"?)\("#).unwrap().captures(body).map(|c| c[1].to_string()) else { continue };
            let Some(entry) = home.get(&name) else { continue };
            for c in regex::Regex::new(r"\bcall [^\n]*@_ZN5metal\d+__metal_(\w+?)I[\w.]*\(").unwrap().captures_iter(body) {
                if !d.iter().any(|x| x.0 == *entry && x.1 == c[1]) {
                    d.push((entry.clone(), c[1].to_string()));
                }
            }
        }
        d
    };
    text = ir::entries_at_stages(&text, &home);
    text = crate::abi::lower(&text, &user, &stages);
    // (after the ABI's lowering: `this` follows an sret parameter until then)
    text = ir::this_attrs(&text);
    text = crate::air::vector_widths(&text, &stages);
    text = ir::prepare_flat(&ir::member_constants(&text), &entries, &stages);
    text = ir::vector_tbaa(&text, &types.tbaa_struct_fields());
    text = ir::handle_tbaa(&text);
    text = ir::user_scalar_conversions(&text);
    // (after the ABI's lowering, which makes the entry points)
    let predicated: Vec<String> = program.functions.iter().filter(|f| f.params.iter().any(|p| p.attrs.iter().any(|a| a.starts_with("function_constant(")))).map(|f| f.name.clone()).collect();
    text = ir::predicate_declaration(&text, &predicated);
    text = intrinsics::apply(&text);
    let step = |input: &str, name: &str, passes: &[&str]| -> Result<String, String> {
        let i = tmp.0.join(format!("{name}.in.ll"));
        let out = tmp.0.join(format!("{name}.ll"));
        std::fs::write(&i, input).map_err(|e| e.to_string())?;
        if let Some(k) = &o.keep {
            // the step's input, kept before it runs: what a failing step saw
            let _ = std::fs::create_dir_all(k);
            let _ = std::fs::copy(&i, k.join(format!("{name}.in.ll")));
        }
        // (a reassociated loop-invariant GEP chain stays inbounds, as Xcode's: our opt's
        // llvm-gep-reassociate-inbounds.patch, metal-clang 15.0.6-bf16.6; AIR's address spaces are
        // disjoint memories where a pointer's is certain, as Xcode's alias analysis has them:
        // llvm-air-address-space-aa.patch, bf16.7, which reads the explicit thread parameters' "air-thread";
        // no phi is a power of two by its recurrence: llvm-no-pow2-recurrence.patch, bf16.8; and in the O2
        // steps, not the frontend's always-inline one, every call inlined through a nounwind call site is
        // nounwind, as Xcode's inliner has it: llvm-inline-nounwind-every-call.patch, bf16.8; a non-canonical
        // integer compare is inverted only when it has one use, as Xcode's InstCombine has it:
        // llvm-icmp-invert-one-use.patch, bf16.10; a constant multiply isn't distributed over an add or subtract with
        // a constant, which rounds differently under fast math: llvm-fmul-no-distribute.patch, bf16.11;
        // and a value compared with an infinity stays compared, though fast math says it's never one:
        // llvm-keep-inf-compare.patch, bf16.12)
        let o2 = name == "o2a" || name == "o2b";
        run(Command::new(tool(o, "opt"))
            .args(passes)
            .args([
                "-instcombine-reassociated-gep-inbounds",
                "-air-address-space-aa",
                "-value-tracking-no-pow2-recurrence",
                "-instcombine-icmp-invert-one-use",
                "-instcombine-fmul-no-distribute",
                "-instsimplify-keep-inf-compare",
            ])
            .args(if o2 { &["-inline-nounwind-every-call"][..] } else { &[][..] })
            .args(["-S", "-o"])
            .arg(&out)
            .arg(&i))?;
        std::fs::read_to_string(&out).map_err(|e| e.to_string())
    };
    // first what Xcode's frontend has no call for (`only_frontend_inlines`), with no scopes for
    // the inlined parameters (Xcode's entry point is the user's function: nothing to inline)
    let keep: std::collections::BTreeSet<String> = home.keys().cloned().collect();
    // the stage functions' blocks simplified first, as Xcode's early passes simplify its entry
    // point (the user's function); where each returns, for its place once inlined
    text = step(&ir::only_frontend_inlines(&ir::tag_user_calls(&text, &home), &keep), "fecfg", &["-passes=function(simplifycfg<bonus-inst-threshold=1;no-forward-switch-cond;no-switch-range-to-icmp;no-switch-to-lookup;keep-loops;no-hoist-common-insts;no-sink-common-insts>)"])?;
    let returns = ir::return_places(&text, &home);
    text = ir::restore_always_inline(&step(&text, "fe", &["-passes=always-inline", "-enable-noalias-to-md-conversion=false"])?);
    text = ir::own_allocas_first(&ir::place_inlined_returns(&ir::drop_inliner_lifetimes(&text), &returns), &entries);
    // (one module text, each step's input dropped as the next is made: a shadowed `let` per step kept
    // every copy of a module of MLX's size alive at once)
    // the module simplification: the stdlib is inlined and constants folded by its end, so
    // conversions become air.convert calls, the markers resolve and moved values are frozen there,
    // before the inliner's walk and the one attribute inference (as Xcode's frontend has them)
    text = step(&ir::conditional_address_spaces(&text), "o2a", &[O2.0.as_str(), "-assume-default-is-flat-addrspace"])?;
    text = intrinsics::apply(&ir::air_conversions(&text));
    text = ir::drop_scope_decls(&text);
    text = ir::resolve_atomics(&text)?;
    text = ir::resolve_as_markers(&text)?;
    text = ir::freeze_moved_values(&text);
    text = step(&text, "infer", &["-passes=infer-address-spaces", "-assume-default-is-flat-addrspace"])?;
    // a collapsed function's calls whose arguments' spaces are certain now call its instances, as Xcode's (cloned)
    let (split, clones) = ir::split_collapsed(&text, &collapsed);
    text = split;
    renames.extend(clones);
    // a thread pointer to pointers in a space, and the local arrays passed to it, in that space (as Xcode's)
    text = ir::pointer_array_params(&text, &user);
    // and a local array of pointers in a space that a call took before inlining (an always-inline helper's parameter)
    text = ir::local_pointer_arrays(&text, &program.pointer_arrays);
    // Metal 3.2's coherent buffers: their loads and stores, SSA values of the entry's parameters in their address space by now
    let coherent: Vec<(String, usize, String, bool)> = program
        .functions
        .iter()
        .flat_map(|f| types.flat_params(f).into_iter().enumerate().filter_map(|(k, p)| p.coherent.clone().map(|s| (f.name.clone(), k, s, p.ty.contains("volatile") || p.desugared.contains("volatile")))).collect::<Vec<_>>())
        .collect();
    text = if coherent.is_empty() { text } else { step(&ir::coherent_accesses(&text, &coherent)?, "coherent", &["-passes=infer-address-spaces", "-assume-default-is-flat-addrspace"])? };
    // from here the entry points' accesses have Xcode's alias scopes (its AIRAliasScopePropagation
    // runs in the inliner's walk, after the module simplification; written again on what O2 left),
    // and constant memory is invariant and immutable to O2 (its attribute inference ignores it) while nothing writes it, as Xcode's alias analysis has it
    // (the inliner adds no noalias scopes for returned values: Xcode's constructors take `this`,
    // which isn't noalias, where ours return through sret, and the scope declarations would
    // count as writes to the attribute inference)
    // the intrinsics resolved since (atomics) get their attributes; Xcode keeps no local value names
    let scoped = ir::xcode_alias_scopes(&ir::tag_user_calls(&ir::thread_pointer_params(&text, &entries), &home), &entries);
    let o2b_in = if ir::constant_memory_immutable(&text) { ir::constant_tbaa(&intrinsics::apply(&ir::constant_loads_invariant(&scoped))) } else { intrinsics::apply(&scoped) };
    text = step(&o2b_in, "o2b", &[O2.1.as_str(), "-assume-default-is-flat-addrspace", "-enable-noalias-to-md-conversion=false"])?;
    text = ir::predicate_init_attrs(&text);
    drop(o2b_in);
    // (the explicit thread parameters' mark, for the alias analysis, has done its work)
    text = text.replace(" \"air-thread\"", "");
    text = ir::restore_constant_tbaa(&text);
    text = ir::disjoint_memmoves(&text);
    text = ir::nounwind_inlined_calls(&text);
    text = ir::air_conversions(&text);
    text = intrinsics::apply(&text);
    text = ir::strip_invariant_loads(&text);
    text = ir::xcode_alias_scopes_kept(&text, &entries);
    text = ir::unwrap_packed(&text);
    text = ir::splat_poison(&text);
    text = ir::place_scalar_conversions(&text);
    text = crate::abi::strip_comdats(&crate::mangle::tbaa_names(&crate::mangle::apply(&text, &renames)));
    // generic pointer parameters: address space 8, and a copy for each space the calls pass
    let specialized = crate::abi::specialize_generic(&text, &generic);
    text = if specialized == text { text } else { step(&specialized, "generic", &["-passes=infer-address-spaces", "-assume-default-is-flat-addrspace"])? };
    let order: Vec<String> = code.constants.iter().map(|c| c.name.clone()).collect();
    // The path made absolute against the working directory, symlinks kept:
    // Xcode records it so (probes through a symlinked directory and with a
    // relative path).
    let source_path = if o.source.is_absolute() { o.source.clone() } else { std::env::current_dir().map(|d| d.join(&o.source)).unwrap_or(o.source.clone()) };
    let mut air_ir = to_air(
        &text,
        &Inputs {
            types: &types,
            program: &program,
            target: &o.target,
            source_path: &source_path.to_string_lossy(),
            source_name: &o.source.to_string_lossy(),
            constants: &constants,
            constant_order: &order,
            predicates: &code.predicates,
            samplers: code.samplers.len(),
        },
    )?;
    // vector loads and stores tagged `omnipotent char` up to AIR 2.8; from 2.9 (macOS and iOS 27) Xcode keeps their
    // element's type, as ours has them by now (probe q48 of 2026-12-19)
    if air.1 < 9 {
        air_ir = ir::vector_access_tbaa(&air_ir);
    }
    let matrix_readers: Vec<String> = {
        let mut r: Vec<String> = Vec::new();
        for (stage, entry) in &home {
            if let Some((_, body)) = crate::text::find_define(&matrix_text, stage) {
                if matrix_globals.iter().any(|g| body.contains(&format!("@{g}"))) && !r.contains(entry) {
                    r.push(entry.clone());
                }
            }
        }
        r
    };
    air_ir = ir::matrix_constant_marks(&air_ir, !matrix_globals.is_empty(), &matrix_readers);
    air_ir = ir::direct_builtin_declares(&air_ir, &direct);
    let qualified: Vec<(String, String)> = program.functions.iter().filter(|f| !f.ns.is_empty()).map(|f| (f.name.clone(), format!("{}{}", f.ns, f.name))).collect();
    air_ir = ir::qualify_entries(&air_ir, &qualified);
    // Xcode keeps no local value names
    air_ir = crate::text::discard_value_names(&air_ir);
    let ll = tmp.0.join("air.ll");
    std::fs::write(&ll, &air_ir).map_err(|e| e.to_string())?;
    let bc = tmp.0.join("air.bc");
    // clang's writer doesn't keep use-list order (llvm-as does by default), so it sorts constants
    run(Command::new(tool(o, "llvm-as")).args(["-preserve-bc-uselistorder=false", "-o"]).arg(&bc).arg(&ll))?;
    if let Some(keep) = &o.keep {
        let _ = std::fs::create_dir_all(keep);
        for f in [cpp_name.as_str(), "out.0.ll", "fe.in.ll", "fe.ll", "o2a.in.ll", "o2a.ll", "infer.ll", "o2b.in.ll", "o2b.ll", "generic.ll", "air.ll"] {
            let _ = std::fs::copy(tmp.0.join(f), keep.join(f));
        }
    }
    let ir = run(Command::new(tool(o, "llvm-dis")).arg("-o").arg("-").arg(&bc))?;
    let air = crate::bitcode::as_xcode(&std::fs::read(&bc).map_err(|e| e.to_string())?, crate::air::PRODUCER, crate::bitcode::Writer::Frontend)?;
    Ok(Output { ir: String::from_utf8_lossy(&ir.stdout).to_string(), air })
}

/// One function's module text -> its bitcode, as metallib writes it.
/// The library functions a metallib carries bodies for (include/__metal_library.metal,
/// written from the public specifications), compiled for `target` through the same
/// pipeline: the AIR module's text, from which library.rs takes what a module declares.
pub fn compile_library(llvm_bin: &Path, target: &Target) -> Result<String, String> {
    let tmp = scratch()?;
    let src = tmp.0.join("__metal_library.metal");
    std::fs::write(&src, include_str!("../include/__metal_library.metal")).map_err(|e| e.to_string())?;
    let o = Options { target: target.clone(), source: src, includes: Vec::new(), defines: Vec::new(), llvm_bin: llvm_bin.to_path_buf(), keep: None };
    Ok(compile(&o)?.ir)
}

/// `llvm.compiler.used` naming only the argument predicates the module's metadata names (none: it goes).
fn own_predicates(ir: &str) -> String {
    let re = regex::Regex::new(r"(?m)^@llvm\.compiler\.used = appending global \[\d+ x i8\*\] \[(.*)\], section .*\n").unwrap();
    let Some(c) = re.captures(ir) else { return ir.to_string() };
    let (node_ref, pred) = (regex::Regex::new(r"![0-9]+").unwrap(), regex::Regex::new(r"@(__metal_implicit_fc_pred_\d+)\b").unwrap());
    // (the text keeps every node: those its stage list reaches)
    let nodes: std::collections::HashMap<&str, &str> = regex::Regex::new(r"(?m)^(![0-9]+) = (.*)$").unwrap().captures_iter(ir).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
    let mut todo: Vec<&str> = regex::Regex::new(r"(?m)^!air\.(?:kernel|vertex|fragment) = (.*)$").unwrap().captures_iter(ir).flat_map(|c| node_ref.find_iter(c.get(1).unwrap().as_str()).map(|m| m.as_str()).collect::<Vec<_>>()).collect();
    let (mut seen, mut named) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    while let Some(n) = todo.pop() {
        if !seen.insert(n) {
            continue;
        }
        let Some(body) = nodes.get(n) else { continue };
        named.extend(pred.captures_iter(body).map(|c| c[1].to_string()));
        todo.extend(node_ref.find_iter(body).map(|m| m.as_str()));
    }
    let keep: Vec<&str> = c[1].split(", i8* ").map(|e| e.trim_start_matches("i8* ")).filter(|e| pred.captures(e).is_some_and(|p| named.contains(&p[1]))).collect();
    let line = if keep.is_empty() {
        String::new()
    } else {
        format!("@llvm.compiler.used = appending global [{} x i8*] [{}], section \"llvm.metadata\"\n", keep.len(), keep.iter().map(|e| format!("i8* {e}")).collect::<Vec<_>>().join(", "))
    };
    re.replace(ir, regex::NoExpand(&line)).to_string()
}

pub fn assemble(llvm_bin: &Path, ir: &str) -> Result<Vec<u8>, String> {
    let tmp = scratch()?;
    let (ll, bc) = (tmp.0.join("f.ll"), tmp.0.join("f.bc"));
    std::fs::write(&ll, ir).map_err(|e| e.to_string())?;
    // function constants this function doesn't read: metallib drops their initialisers'
    // stores, as GlobalOpt does (opt takes no AIR triple, so it borrows spir64's)
    if ir.contains("\"air.fc_initializer\"") {
        // the argument predicates this function's descriptors name (llvm.compiler.used keeps every one;
        // metallib keeps the function's own: probe q58, 2026-12-21)
        let ir = &own_predicates(ir);
        let triple = regex::Regex::new(r#"(?m)^target triple = "(.*)""#).unwrap().captures(ir).map(|c| c[1].to_string()).unwrap_or_default();
        std::fs::write(&ll, ir.replacen(&format!("target triple = \"{triple}\""), "target triple = \"spir64-unknown-unknown\"", 1)).map_err(|e| e.to_string())?;
        let opt_ll = tmp.0.join("f.opt.ll");
        run(Command::new(llvm_bin.join("opt")).args(["-passes=globalopt,globaldce", "-S", "-o"]).arg(&opt_ll).arg(&ll))?;
        let text = std::fs::read_to_string(&opt_ll).map_err(|e| e.to_string())?;
        // and the function constants whose initialiser went
        let gone: Vec<String> = regex::Regex::new(r"(?m)^(![0-9]+) = distinct !\{null, ").unwrap().captures_iter(&text).map(|c| c[1].to_string()).collect();
        let text = regex::Regex::new(r"(?m)^!air\.function_constants = !\{(.*)\}$")
            .unwrap()
            .replace(&text, |c: &regex::Captures| {
                let keep: Vec<&str> = c[1].split(", ").filter(|r| !gone.iter().any(|g| g == r)).collect();
                if keep.is_empty() { String::new() } else { format!("!air.function_constants = !{{{}}}", keep.join(", ")) }
            })
            .to_string();
        std::fs::write(&ll, text.replacen("target triple = \"spir64-unknown-unknown\"", &format!("target triple = \"{triple}\""), 1)).map_err(|e| e.to_string())?;
    }
    run(Command::new(llvm_bin.join("llvm-as")).args(["-preserve-bc-uselistorder=false", "-o"]).arg(&bc).arg(&ll))?;
    crate::bitcode::as_xcode(&std::fs::read(&bc).map_err(|e| e.to_string())?, crate::air::PRODUCER, crate::bitcode::Writer::Metallib)
}

/// Disassemble an .air file (for `metallib`).
pub fn disassemble(llvm_bin: &Path, air: &Path) -> Result<String, String> {
    let out = run(Command::new(llvm_bin.join("llvm-dis")).arg("-o").arg("-").arg(air))?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// The LLVM 15 tools: `--llvm-bin`, else $METAL_LLVM_BIN.
pub fn llvm_bin(flag: Option<String>) -> Result<PathBuf, String> {
    flag.or_else(|| std::env::var("METAL_LLVM_BIN").ok()).map(PathBuf::from).ok_or_else(|| "the LLVM 15 tools: pass --llvm-bin DIR or set METAL_LLVM_BIN".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_module_keeps_only_its_own_predicates() {
        let used = "@llvm.compiler.used = appending global [2 x i8*] [i8* addrspacecast (i8 addrspace(2)* @__metal_implicit_fc_pred_0 to i8*), i8* addrspacecast (i8 addrspace(2)* @__metal_implicit_fc_pred_1 to i8*)], section \"llvm.metadata\"\n";
        // the text keeps every node: the stage list reaches pred_1's alone
        let ir = format!("{used}\n!air.kernel = !{{!0}}\n!0 = !{{void ()* @k, !1}}\n!1 = !{{!2}}\n!2 = !{{i32 0, !\"air.function_constant\", !3}}\n!3 = !{{i8 addrspace(2)* @__metal_implicit_fc_pred_1, !\"bool\", !\"b\"}}\n!4 = !{{i8 addrspace(2)* @__metal_implicit_fc_pred_0, !\"bool\", !\"a\"}}\n");
        let out = own_predicates(&ir);
        assert!(out.contains("@llvm.compiler.used = appending global [1 x i8*] [i8* addrspacecast (i8 addrspace(2)* @__metal_implicit_fc_pred_1 to i8*)], section \"llvm.metadata\"\n"), "{out}");
        // none named: it goes
        let out = own_predicates(&format!("{used}\n!air.kernel = !{{!0}}\n!0 = !{{void ()* @k}}\n"));
        assert!(!out.contains("llvm.compiler.used"), "{out}");
    }
}
