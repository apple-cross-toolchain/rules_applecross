//! Xcode's mangled names for the user's functions. Codegen compiles flat, so
//! its names lack the address spaces of pointer and reference parameters;
//! Xcode's carry them as vendor qualifiers (device: U9MTLdevice, constant:
//! U11MTLconstant, which is const too, threadgroup: U14MTLthreadgroup; an
//! explicit thread isn't in them). The
//! AST pass's source has the address spaces, so clang mangles them there
//! (U3AS<n>): each function's name in both, paired, gives the renaming.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

/// Each function declaration's (name, mangled name, type) in a JSON AST dump, in order.
/// `decls` of clang's JSON AST as it's read, keeping only what isn't scanned yet (an MLX source's AST
/// is hundreds of megabytes, which read whole and copied came to gigabytes).
pub fn decls_from(mut r: impl std::io::Read) -> std::io::Result<Vec<(String, String, String)>> {
    let kind = regex!(r#""kind": "(?:FunctionDecl|CXXMethodDecl)","#);
    let triple = regex!(r#""name": "([^"]*)",\s*"mangledName": "([^"]*)",\s*"type": \{\s*"qualType": "((?:[^"\\]|\\.)*)""#);
    let (mut out, mut buf, mut chunk) = (Vec::new(), String::new(), vec![0u8; 1 << 20]);
    let mut pending: Vec<u8> = Vec::new();
    let mut eof = false;
    while !eof {
        let n = r.read(&mut chunk)?;
        eof = n == 0;
        pending.extend_from_slice(&chunk[..n]);
        // (whole UTF-8 characters only; the rest waits for the next read)
        let valid = match std::str::from_utf8(&pending) {
            Ok(t) => t.len(),
            Err(e) if eof || e.error_len().is_some() => {
                buf.push_str(&String::from_utf8_lossy(&pending));
                pending.clear();
                0
            }
            Err(e) => e.valid_up_to(),
        };
        buf.push_str(std::str::from_utf8(&pending[..valid]).unwrap());
        pending.drain(..valid);
        let mut pos = 0;
        while let Some(k) = kind.find_at(&buf, pos) {
            // a function's triple, whole: before the end of what's read (its closing quote may be the last byte), or at the end
            match triple.captures_at(&buf, k.end()) {
                Some(c) if eof || c.get(0).unwrap().end() < buf.len() => {
                    out.push((c[1].to_string(), c[2].to_string(), c[3].replace("\\\"", "\"")));
                    pos = c.get(0).unwrap().end();
                }
                _ => {
                    pos = k.start();
                    break;
                }
            }
        }
        // what's scanned goes; a kind not found yet may begin in the last bytes
        let keep_from = if kind.find_at(&buf, pos).is_some() { pos } else { pos.max(buf.len().saturating_sub(64)) };
        let keep_from = (0..=keep_from).rev().find(|&i| buf.is_char_boundary(i)).unwrap_or(0);
        buf.drain(..keep_from);
    }
    Ok(out)
}

pub fn decls(json: &str) -> Vec<(String, String, String)> {
    // each function's kind, then the first name, mangled name and type after it (one regex spanning
    // both, `[\s\S]*?` between, took minutes on MLX's ASTs)
    let kind = regex!(r#""kind": "(?:FunctionDecl|CXXMethodDecl)","#);
    let triple = regex!(r#""name": "([^"]*)",\s*"mangledName": "([^"]*)",\s*"type": \{\s*"qualType": "((?:[^"\\]|\\.)*)""#);
    let (mut out, mut pos) = (Vec::new(), 0);
    while let Some(k) = kind.find_at(json, pos) {
        let Some(c) = triple.captures_at(json, k.end()) else { break };
        out.push((c[1].to_string(), c[2].to_string(), c[3].replace("\\\"", "\"")));
        pos = c.get(0).unwrap().end();
    }
    out
}

/// The address space of each parameter of a function type that is a pointer or
/// reference into one (`float (__attribute__((address_space(1))) float *, uint)`), and 9 for
/// an explicit thread one (marked `__attribute__((noderef))` in the names pass).
/// A function type's parameters' inner spaces: for a thread pointer or reference to pointers (two levels,
/// the outer in no space but thread), the space of the pointers it points to; None for any other parameter.
pub fn param_inner_spaces(fn_type: &str) -> Vec<Option<u32>> {
    let Some(close) = fn_type.rfind(')') else { return vec![] };
    let b = fn_type.as_bytes();
    let mut depth = 0;
    let Some(open) = (0..=close).rev().find(|&i| {
        match b[i] {
            b')' => depth += 1,
            b'(' => depth -= 1,
            _ => {}
        }
        depth == 0
    }) else {
        return vec![];
    };
    let params = &fn_type[open + 1..close];
    if params.trim().is_empty() || params.trim() == "void" {
        return vec![];
    }
    crate::text::split_args(params)
        .iter()
        .map(|p| {
            let p = p.trim();
            if p.contains('(') && !p.contains("__attribute__") {
                return None;
            }
            let marks: Vec<usize> = p.match_indices(['*', '&']).map(|(i, _)| i).collect();
            if marks.len() != 2 {
                return None;
            }
            let outer = &p[marks[0] + 1..marks[1]];
            let inner = &p[..marks[0]];
            if outer.contains("address_space") {
                return None;
            }
            regex!(r"address_space\((\d)\)").captures(inner).and_then(|c| c[1].parse().ok()).filter(|n| matches!(n, 1..=3))
        })
        .collect()
}

pub fn param_spaces(fn_type: &str) -> Vec<Option<u32>> {
    let Some(open) = fn_type.rfind(')').and_then(|close| {
        let b = fn_type.as_bytes();
        let mut depth = 0;
        (0..=close).rev().find(|&i| {
            match b[i] {
                b')' => depth += 1,
                b'(' => depth -= 1,
                _ => {}
            }
            depth == 0
        })
    }) else {
        return vec![];
    };
    let params = &fn_type[open + 1..fn_type.rfind(')').unwrap()];
    if params.trim().is_empty() || params.trim() == "void" {
        return vec![];
    }
    crate::text::split_args(params)
        .iter()
        .map(|p| {
            if !p.contains('*') && !p.contains('&') {
                return None;
            }
            // the outermost pointer's or reference's own space: what qualifies its pointee, after any pointer
            // inside it (`device const ushort *const x[N]`, decayed, is a thread pointer to device pointers)
            let p = p.trim();
            let last = p.rfind(['*', '&']).unwrap();
            let pointee = &p[p[..last].rfind(['*', '&']).map_or(0, |i| i + 1)..last];
            if pointee.contains("__attribute__((noderef))") {
                Some(9)
            } else {
                regex!(r"address_space\((\d)\)").captures(pointee).and_then(|c| c[1].parse().ok())
            }
        })
        .collect()
}

/// A user function as Xcode has it: its name, and its parameters' address spaces.
#[derive(Clone, Debug, Default)]
pub struct Xcode {
    pub name: String,
    pub spaces: Vec<Option<u32>>,
    /// Each parameter that is a thread pointer (or reference) to pointers in a space: that space
    /// (`device const ushort * const x[N]`, an array parameter, decayed: 1).
    pub inner: Vec<Option<u32>>,
}

/// Flat name -> Xcode's name and parameter address spaces, for functions with
/// pointers or references into an address space (an explicit thread one included), or a half in their name.
pub fn user_functions(with_spaces: &[(String, String, String)], flat: &[(String, String)]) -> HashMap<String, Xcode> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut by_key: HashMap<(String, usize), (&str, &str)> = HashMap::new();
    for (n, m, t) in with_spaces {
        let k = seen.entry(n).or_insert(0);
        by_key.insert((n.clone(), *k), (m, t));
        *k += 1;
    }
    // A name with fewer declarations flat than with spaces has instances that differ only in an address
    // space (`dequantize<…, threadgroup float *>` and `<…, float *>`), one function flat: its declarations
    // don't pair by their order, and a function given another's spaces would read and write the wrong memory.
    // (More flat ones is no collapse: the entry points' wrappers declare the stage functions again.) So is a
    // name with two declarations whose mangled names are one without their address spaces (with the
    // substitutions those shift renumbered), where another declaration evens the count.
    let bare = |m: &str| {
        let b = regex!(r"U3AS\d").replace_all(m, "");
        regex!(r"S[0-9A-Z]*_").replace_all(&b, "S_").to_string()
    };
    let mut flat_counts: HashMap<&str, usize> = HashMap::new();
    for (n, _) in flat {
        *flat_counts.entry(n).or_insert(0) += 1;
    }
    let mut collapsed: std::collections::HashSet<&str> = flat_counts.iter().filter(|(n, c)| seen.get(*n).is_some_and(|s| s > *c)).map(|(n, _)| *n).collect();
    // each bare name's declarations with spaces (their mangled names, distinct)
    let mut by_bare: HashMap<(&str, String), Vec<(&str, &str)>> = HashMap::new();
    for (n, m, t) in with_spaces {
        let v = by_bare.entry((n.as_str(), bare(m))).or_default();
        if !v.iter().any(|(x, _)| *x == m) {
            v.push((m.as_str(), t.as_str()));
        }
    }
    for ((n, _), v) in &by_bare {
        if v.len() > 1 {
            collapsed.insert(n);
        }
    }
    // A collapsed name's declarations pair by their bare names instead: each flat one with the one declaration
    // with spaces that is it without them; one that is two (the collapse itself) or none stays flat
    // (APPLECROSS_METAL_FIELD_LOG prints the count).
    let mut unpaired = 0;
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut out = HashMap::new();
    for (n, m) in flat {
        let k = seen.entry(n).or_insert(0);
        let pair = if collapsed.contains(n.as_str()) {
            match by_bare.get(&(n.as_str(), bare(m))).map(|v| v.as_slice()) {
                Some([one]) => Some(*one),
                _ => {
                    unpaired += 1;
                    None
                }
            }
        } else {
            by_key.get(&(n.clone(), *k)).copied()
        };
        if let Some((a, t)) = pair {
            if a.contains("U3AS") || a.contains("DF16_") || t.contains("__attribute__((noderef))") {
                out.insert(m.clone(), Xcode { name: xcode_spelling(a), spaces: param_spaces(t), inner: param_inner_spaces(t) });
            }
        }
        *k += 1;
    }
    if std::env::var_os("APPLECROSS_METAL_FIELD_LOG").is_some() {
        eprintln!("user_functions: {} names with instances that differ only in an address space; {unpaired} declarations left flat", collapsed.len());
    }
    out
}

/// The collapsed functions (instances that differ only in an address space, one function flat): flat name ->
/// each instance as Xcode has it (its name and its parameters' spaces), for ir::split_collapsed to clone.
pub fn collapsed_instances(with_spaces: &[(String, String, String)], flat: &[(String, String)]) -> HashMap<String, Vec<Xcode>> {
    let bare = |m: &str| {
        let b = regex!(r"U3AS\d").replace_all(m, "");
        regex!(r"S[0-9A-Z]*_").replace_all(&b, "S_").to_string()
    };
    let mut by_bare: HashMap<(&str, String), Vec<(&str, &str)>> = HashMap::new();
    for (n, m, t) in with_spaces {
        let v = by_bare.entry((n.as_str(), bare(m))).or_default();
        if !v.iter().any(|(x, _)| *x == m) {
            v.push((m.as_str(), t.as_str()));
        }
    }
    let mut out = HashMap::new();
    for (n, m) in flat {
        if let Some(v) = by_bare.get(&(n.as_str(), bare(m))).filter(|v| v.len() > 1) {
            out.insert(m.clone(), v.iter().map(|(a, t)| Xcode { name: xcode_spelling(a), spaces: param_spaces(t), inner: param_inner_spaces(t) }).collect());
        }
    }
    out
}

/// Xcode's name -> the indices of a free function's generic parameters: pointers and
/// references with no address space (MSL's generic one, which Xcode specializes).
pub fn generic_params(with_spaces: &[(String, String, String)]) -> HashMap<String, Vec<usize>> {
    let mut out = HashMap::new();
    for (_, m, t) in with_spaces {
        // free functions only (a method's object is another matter)
        if !regex!(r"^_Z\d").is_match(m) {
            continue;
        }
        let params = generic_indices(t);
        if !params.is_empty() {
            out.insert(xcode_spelling(m), params);
        }
    }
    out
}

fn generic_indices(fn_type: &str) -> Vec<usize> {
    let spaces = param_spaces(fn_type);
    let Some(open) = fn_type.find('(') else { return vec![] };
    let close = fn_type.rfind(')').unwrap_or(fn_type.len());
    let params = &fn_type[open + 1..close];
    if params.trim().is_empty() || params.trim() == "void" {
        return vec![];
    }
    crate::text::split_args(params)
        .iter()
        .enumerate()
        .filter(|(i, p)| (p.contains('*') || p.contains('&')) && !p.contains('(') && spaces.get(*i).copied().flatten().is_none())
        .map(|(i, _)| i)
        .collect()
}

/// clang's address-space qualifiers as Xcode spells them (constant implies const),
/// and half: our `_Float16` is `DF16_`, Xcode's half `Dh` (builtin types both, never
/// substitution candidates, so nothing else renumbers).
pub fn xcode_spelling(mangled: &str) -> String {
    let s = regex!(r"U3AS2(K?)").replace_all(mangled, "U11MTLconstantK");
    s.replace("U3AS1", "U9MTLdevice").replace("U3AS3", "U14MTLthreadgroup").replace("U3AS9", "U9MTLthread").replace("DF16_", "Dh")
}

/// The functions of `ir` renamed.
pub fn apply(ir: &str, renames: &HashMap<String, String>) -> String {
    if renames.is_empty() {
        return ir.to_string();
    }
    // functions and their comdats, and their statics (`_ZZ<function>E<name>`; a kernel's
    // without the L kernel_statics took from it)
    regex!(r"([@$])(_Z[\w.$]+)")
        .replace_all(ir, |c: &regex::Captures| {
            if let Some(n) = renames.get(&c[2]) {
                return format!("{}{n}", &c[1]);
            }
            let Some(inner) = c[2].strip_prefix("_ZZ") else { return c[0].to_string() };
            for (k, v) in renames {
                let (enc, to) = (&k[2..], &v[2..]);
                for (enc, to) in [(enc, to), (enc.strip_prefix('L').unwrap_or(enc), to.strip_prefix('L').unwrap_or(to))] {
                    if let Some(rest) = inner.strip_prefix(enc).filter(|r| r.starts_with('E')) {
                        return format!("{}_ZZ{to}{rest}", &c[1]);
                    }
                }
            }
            c[0].to_string()
        })
        .to_string()
}

/// TBAA's type names (`!"_ZTS..."`) with Xcode's half (`Dh`, ours `DF16_`): a struct over halves,
/// `_ZTSN3mlx5steel8BlockMMAIDhDh...` (as xcode_spelling, builtin types both, so nothing renumbers).
pub fn tbaa_names(ir: &str) -> String {
    if !ir.contains("DF16_") {
        return ir.to_string();
    }
    regex!(r#"!"_ZTS[^"]*""#).replace_all(ir, |c: &regex::Captures| c[0].replace("DF16_", "Dh")).to_string()
}

/// A kernel's statics (its threadgroup variables) named as Xcode names them, in a
/// function that isn't static (`_ZZ9tg_reduce...E6shared`): we make the stage
/// functions (`stages`, `_ZL...`) static.
pub fn kernel_statics(ir: &str, stages: &[String]) -> String {
    // all at once, in the stages' order (leftmost-first, as replacing one stage after another did):
    // a whole-module replace per stage was quadratic on MLX's thousands
    let encs: Vec<&str> = stages.iter().filter_map(|s| s.strip_prefix("_ZL")).collect();
    if encs.is_empty() {
        return ir.to_string();
    }
    let alts: Vec<String> = encs.iter().map(|e| regex::escape(&format!("@_ZZL{e}E"))).collect();
    let re = regex::RegexBuilder::new(&alts.join("|")).size_limit(1 << 30).dfa_size_limit(1 << 28).build().unwrap();
    re.replace_all(ir, |c: &regex::Captures| format!("@_ZZ{}", &c[0][5..])).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn tbaa_type_names_have_xcodes_half() {
        let ir = "!5 = !{!\"_ZTSN3mlx5steel8BlockMMAIDF16_DF16_Li64EEE\", !6, i64 0}\ndefine void @_Z1fDF16_(half %h) {\n  ret void\n}\n";
        let out = tbaa_names(ir);
        assert!(out.contains("!\"_ZTSN3mlx5steel8BlockMMAIDhDhLi64EEE\"") && out.contains("@_Z1fDF16_("), "{out}");
    }

    use super::*;

    #[test]
    fn decls_read_as_a_stream_are_decls() {
        let mut json = String::new();
        for i in 0..2000 {
            json.push_str(&format!("{{\n  \"kind\": \"FunctionDecl\",\n  \"loc\": {{}},\n  \"name\": \"f{i}\",\n  \"mangledName\": \"_Z2f{i}v\",\n  \"type\": {{\n    \"qualType\": \"void (const char *\\\"q\\\", int)\"\n  }}\n}},\n{{\n  \"kind\": \"VarDecl\",\n  \"name\": \"v{i}\"\n}},\n"));
        }
        struct Slow<'a>(&'a [u8], usize);
        impl std::io::Read for Slow<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = self.1.min(b.len()).min(self.0.len());
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        for step in [1, 7, 64, 1 << 20] {
            assert_eq!(decls_from(Slow(json.as_bytes(), step)).unwrap(), decls(&json), "{step}");
        }
    }

    #[test]
    fn a_kernels_statics_follow_its_name() {
        let ir = "@_ZZL1kPfE6shared = internal addrspace(3) global [16 x float] undef\n@_ZZL1hPfE1t = internal global i32 0\n";
        let ir = kernel_statics(ir, &["_ZL1kPf".to_string()]);
        assert!(ir.starts_with("@_ZZ1kPfE6shared = "));
        let renames: HashMap<String, String> = [("_ZL1kPf".to_string(), "_ZL1kPU9MTLdevicef".to_string()), ("_ZL1hPf".to_string(), "_ZL1hPU9MTLdevicef".to_string())].into();
        let out = apply(&ir, &renames);
        assert!(out.contains("@_ZZ1kPU9MTLdevicefE6shared = "), "{out}");
        // a static helper's statics keep its L
        assert!(out.contains("@_ZZL1hPU9MTLdevicefE1t = "), "{out}");
    }

    #[test]
    fn spells_address_spaces_as_xcode() {
        assert_eq!(xcode_spelling("_Z1fPU3AS1fRU3AS2K1SPU3AS3fPU3AS2f"), "_Z1fPU9MTLdevicefRU11MTLconstantK1SPU14MTLthreadgroupfPU11MTLconstantKf");
        assert_eq!(xcode_spelling("_Z2g5RU3AS9K1S"), "_Z2g5RU9MTLthreadK1S");
        assert_eq!(xcode_spelling("_Z3lumDv3_DF16_"), "_Z3lumDv3_Dh");
    }

    #[test]
    fn generic_parameters_are_those_with_no_space() {
        assert_eq!(generic_indices("void (float &)"), vec![0]);
        assert_eq!(generic_indices("float (float & __attribute__((noderef)), const S &, float)"), vec![1]);
        assert!(generic_indices("void (__attribute__((address_space(1))) float *)").is_empty());
    }

    #[test]
    fn parameter_address_spaces() {
        assert_eq!(param_spaces("float (__attribute__((address_space(1))) float *, uint)"), vec![Some(1), None]);
        assert_eq!(param_spaces("void (const __attribute__((address_space(2))) S &, float (*)(int))"), vec![Some(2), None]);
        // a thread pointer to device pointers (an array parameter, decayed)
        assert_eq!(param_spaces("void (const __attribute__((address_space(1))) ushort *const *, int)"), vec![None, None]);
        assert_eq!(param_spaces("void (__attribute__((address_space(1))) float *__attribute__((address_space(3))) *)"), vec![Some(3)]);
        assert_eq!(param_inner_spaces("void (const __attribute__((address_space(1))) ushort *const *, int, __attribute__((address_space(1))) float *__attribute__((noderef)) &)"), vec![Some(1), None, Some(1)]);
        assert_eq!(param_inner_spaces("void (__attribute__((address_space(1))) float *__attribute__((address_space(3))) *, float **)"), vec![None, None]);
    }

    #[test]
    fn pairs_declarations_by_name_and_order() {
        let a = vec![("f".to_string(), "_Z1fPU3AS1f".to_string(), "float (__attribute__((address_space(1))) float *)".to_string()), ("f".to_string(), "_Z1fi".to_string(), "float (int)".to_string())];
        let b = vec![("f".to_string(), "_Z1fPf".to_string()), ("f".to_string(), "_Z1fi".to_string())];
        let r = user_functions(&a, &b);
        assert_eq!(r.get("_Z1fPf").map(|x| x.name.as_str()), Some("_Z1fPU9MTLdevicef"));
        assert_eq!(r.get("_Z1fPf").map(|x| x.spaces.clone()), Some(vec![Some(1)]));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn instances_that_differ_only_in_a_space_are_not_paired() {
        // dequantize<threadgroup float *> and dequantize<float *>: one function flat
        let a = vec![("d".to_string(), "_Z1dIPU3AS3fEvT_".to_string(), "void (__attribute__((address_space(3))) float *)".to_string()), ("d".to_string(), "_Z1dIPfEvT_".to_string(), "void (float *)".to_string())];
        let b = vec![("d".to_string(), "_Z1dIPfEvT_".to_string())];
        assert!(user_functions(&a, &b).is_empty());
        // another instance of a collapsed name, with a space of its own, still pairs
        let mut a3 = a.clone();
        a3.push(("d".to_string(), "_Z1dIPU3AS1iEvT_".to_string(), "void (__attribute__((address_space(1))) int *)".to_string()));
        let b3 = vec![("d".to_string(), "_Z1dIPfEvT_".to_string()), ("d".to_string(), "_Z1dIPiEvT_".to_string())];
        let r3 = user_functions(&a3, &b3);
        assert!(!r3.contains_key("_Z1dIPfEvT_"), "{r3:?}");
        assert_eq!(r3.get("_Z1dIPiEvT_").map(|x| x.spaces.clone()), Some(vec![Some(1)]), "{r3:?}");
        // the same where another declaration of the name evens the count
        let mut a2 = a.clone();
        a2.push(("d".to_string(), "_Z1dIiEvT_".to_string(), "void (int)".to_string()));
        let b2 = vec![("d".to_string(), "_Z1dIPfEvT_".to_string()), ("d".to_string(), "_Z1dIiEvT_".to_string()), ("d".to_string(), "_Z1dv".to_string())];
        let r = user_functions(&a2, &b2);
        // (the collapsed instances stay flat; the name's other declarations pair by their bare names)
        assert!(!r.contains_key("_Z1dIPfEvT_"), "{r:?}");
        // a stage function declared again flat (its entry point's wrapper) still pairs
        let a = vec![("k".to_string(), "_Z1kPU3AS1f".to_string(), "void (__attribute__((address_space(1))) float *)".to_string())];
        let b = vec![("k".to_string(), "_Z1kPf".to_string()), ("k".to_string(), "_Z1kPf".to_string())];
        assert_eq!(user_functions(&a, &b).len(), 1);
    }
}
