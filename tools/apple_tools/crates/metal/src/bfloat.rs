//! bfloat. MSL's `bfloat` is clang's `__bf16`, which our clang (toolchain/metal_clang: a backport
//! of open-source clang) makes an arithmetic type on spir64: the IR carries LLVM's `bfloat` type
//! itself, with arithmetic, conversions and constants in it, mangled `DF16b`, as Xcode's output
//! has it (probes5 of 2026-12-08). What is left to do on clang's output:
//! - the TBAA type is named "bfloat", as Xcode's is (clang names it "__bf16");
//! - half <-> bfloat conversions, which the stdlib makes through markers (`__msl_bf16_to_f16`,
//!   `__msl_f16_to_bf16`, and their vector forms; clang has no conversion between the two), become
//!   AIR's `air.convert.f.f16.f.bf16` and back, as Xcode's are;
//! - and the checks that fail loudly: a marker whose types aren't bfloat on one side and half on the
//!   other, or any trace of the old `__fp16` stand-in (whose constants folded through half's range),
//!   stops the compile.

use regex::Regex;
use std::sync::LazyLock;

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

/// `n`-wide suffix of a type for the air.convert names.
fn suffix(t: &str) -> Option<String> {
    let (n, e) = match regex!(r"^<(\d+) x (\w+)>$").captures(t.trim()) {
        Some(c) => (Some(c[1].to_string()), c[2].to_string()),
        None => (None, t.trim().to_string()),
    };
    let e = match e.as_str() {
        "half" => "f16",
        "bfloat" => "bf16",
        _ => return None,
    };
    Some(n.map(|n| format!("v{n}{e}")).unwrap_or(e.to_string()))
}

pub fn lower(ir: &str) -> Result<String, String> {
    if ir.contains("!\"__fp16\"") {
        return Err("bfloat: the __fp16 stand-in is in the module; bfloat is __bf16 (our clang, toolchain/metal_clang)".to_string());
    }
    let marker = regex!(r"(?m)^(\s*)(%[\w.]+) = (?:tail )?call (?:fast )?(?:noundef )?(<\d+ x \w+>|\w+) @__msl_(bf16_to_f16|f16_to_bf16)(?:_v\d)?\((<\d+ x \w+>|\w+) (?:noundef )?(%[\w.]+)\)[^\n]*$");
    let mut declares: Vec<String> = Vec::new();
    let mut err = None;
    let out = marker
        .replace_all(ir, |c: &regex::Captures| {
            let (ind, r, rt, dir, at, v) = (&c[1], &c[2], &c[3], &c[4], &c[5], &c[6]);
            let (want_from, want_to) = if dir == "bf16_to_f16" { ("bfloat", "half") } else { ("half", "bfloat") };
            let elem = |t: &str| regex!(r"^<\d+ x (\w+)>$").captures(t).map(|c| c[1].to_string()).unwrap_or(t.to_string());
            if elem(at) != want_from || elem(rt) != want_to {
                err.get_or_insert(format!("bfloat: __msl_{dir} takes {at} to {rt}, not {want_from} to {want_to}"));
                return c[0].to_string();
            }
            let (Some(ds), Some(ss)) = (suffix(rt), suffix(at)) else {
                err.get_or_insert(format!("bfloat: no conversion for {}", c[0].trim()));
                return c[0].to_string();
            };
            let name = format!("air.convert.f.{ds}.f.{ss}");
            let d = format!("declare {rt} @{name}({at})");
            if !declares.contains(&d) {
                declares.push(d);
            }
            format!("{ind}{r} = tail call fast {rt} @{name}({at} {v})")
        })
        .to_string();
    if let Some(e) = err {
        return Err(e);
    }
    // the markers' declarations go, the conversions' come after the module's functions
    let mut out = regex!(r"(?m)^declare [^\n]*@__msl_(?:bf16_to_f16|f16_to_bf16)(?:_v\d)?\([^\n]*\n\n?").replace_all(&out, "").to_string();
    if !declares.is_empty() {
        let at = out.rfind("\n}\n").map(|i| i + 3).unwrap_or(out.len());
        let block: String = declares.iter().map(|d| format!("\n{d}\n")).collect();
        out.insert_str(at, &block);
    }
    Ok(out.replace("!\"__bf16\"", "!\"bfloat\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TBAA: &str = "!0 = !{!\"Simple C++ TBAA\"}\n!1 = !{!\"omnipotent char\", !0, i64 0}\n!2 = !{!\"__bf16\", !1, i64 0}\n!3 = !{!\"_Float16\", !1, i64 0}\n!4 = !{!2, !2, i64 0}\n!5 = !{!3, !3, i64 0}\n";

    #[test]
    fn mixed_half_and_bfloat_kernel_keeps_each_type_and_names_the_tbaa_type_as_xcode() {
        let ir = format!(
            "; module\ndefine void @k(bfloat addrspace(1)* %a, half addrspace(1)* %h, float addrspace(1)* %o) {{\nentry:\n  %x = load bfloat, bfloat addrspace(1)* %a, align 2, !tbaa !4\n  %y = load half, half addrspace(1)* %h, align 2, !tbaa !5\n  %ex = fpext bfloat %x to float\n  %ey = fpext half %y to float\n  %s = fadd fast float %ex, %ey\n  store float %s, float addrspace(1)* %o, align 4\n  ret void\n}}\n{TBAA}"
        );
        let out = lower(&ir).unwrap();
        assert!(out.contains("%x = load bfloat") && out.contains("%y = load half"), "{out}");
        assert!(out.contains("!2 = !{!\"bfloat\", !1, i64 0}") && out.contains("!{!\"_Float16\""), "{out}");
    }

    #[test]
    fn half_bfloat_markers_become_air_conversions() {
        let ir = "; module\ndeclare half @__msl_bf16_to_f16(bfloat)\n\ndeclare <4 x bfloat> @__msl_f16_to_bf16_v4(<4 x half>)\n\ndefine half @f(bfloat %b, <4 x half> %v) {\nentry:\n  %h = call half @__msl_bf16_to_f16(bfloat noundef %b)\n  %w = call <4 x bfloat> @__msl_f16_to_bf16_v4(<4 x half> noundef %v)\n  ret half %h\n}\n";
        let out = lower(ir).unwrap();
        assert!(out.contains("%h = tail call fast half @air.convert.f.f16.f.bf16(bfloat %b)"), "{out}");
        assert!(out.contains("%w = tail call fast <4 x bfloat> @air.convert.f.v4bf16.f.v4f16(<4 x half> %v)"), "{out}");
        assert!(out.contains("declare half @air.convert.f.f16.f.bf16(bfloat)") && !out.contains("__msl_"), "{out}");
    }

    #[test]
    fn a_marker_of_the_wrong_types_fails() {
        let ir = "; module\ndefine half @f(half %b) {\nentry:\n  %h = call half @__msl_bf16_to_f16(half %b)\n  ret half %h\n}\n";
        assert!(lower(ir).unwrap_err().contains("takes half to half"));
    }

    #[test]
    fn the_old_stand_in_fails() {
        let ir = format!("; module\n{}", TBAA.replace("__bf16", "__fp16"));
        assert!(lower(&ir).is_err());
    }
}
