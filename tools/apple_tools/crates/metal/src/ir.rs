//! Passes over LLVM IR text between clang and AIR.

use crate::ast::Function;
use crate::text::{balanced, map_functions, replace_all, split_args};
use crate::types::Types;
use regex::{Captures, Regex};
use std::collections::BTreeSet;
use std::sync::LazyLock;

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

/// AIR functions return small structs directly; spir64 lowers them to sret.
fn return_type(cname: &str) -> Option<&'static str> {
    let r = regex!(r"(__ret_\w+)").captures(cname)?;
    Some(match &r[1] {
        "__ret_v4f32" => "{ <4 x float>, i8 }",
        "__ret_v4f16" => "{ <4 x half>, i8 }",
        "__ret_f32" => "{ float, i8 }",
        "__ret_v4u32" | "__ret_v4i32" => "{ <4 x i32>, i8 }",
        _ => return None,
    })
}

/// The handle a record of one opaque `_..._t` pointer wraps: our stdlib's
/// textures and samplers, which Xcode's frontend has as builtin handle types.
pub fn wrapped_handle(body: &str) -> Option<&str> {
    regex!(r"^\{ (%struct\._\w+_t addrspace\(\d\)\*) \}$").captures(body.trim()).map(|c| c.get(1).unwrap().as_str())
}

/// LLVM numbers a clashing struct name (`struct.metal::matrix.2`) from one
/// counter for the whole module. Our stdlib's records that Xcode's headers
/// lack (helpers with a `__` name, wrapped handles) clash too: each user
/// type's number drops by those clashes numbered before it.
pub fn renumber_types(ir: &str) -> String {
    let helpers: Vec<u64> = regex!(r#"(?m)^%"?(?:struct|class|union)\.(.*?)\.(\d+)"? = type (.*)$"#)
        .captures_iter(ir)
        .filter(|c| c[1].split("::").any(|p| p.starts_with("__")) || wrapped_handle(&c[3]).is_some())
        .filter_map(|c| c[2].parse().ok())
        .collect();
    if helpers.is_empty() {
        return ir.to_string();
    }
    // (a use ends where a type can: `[2 x %"struct.S.2"]`, `{ %struct.S.2}`)
    replace_all(ir, regex!(r#"%("?)((?:struct|class|union)\.[^"\s,*()]*?)\.(\d+)("?)([\s,*()\]}>]|$)"#), |c| {
        let n: u64 = c[3].parse().unwrap();
        // the counter is the module's, so a helper's number is its own
        let n = if helpers.contains(&n) || c[1] != c[4] { n } else { n - helpers.iter().filter(|&&h| h < n).count() as u64 };
        format!("%{}{}.{n}{}{}", &c[1], &c[2], &c[4], &c[5])
    })
}

/// A kernel's threadgroup variables, statics in rewrite::threadgroup_locals' section:
/// in address space 3 with no initial value, as Xcode's (`@_ZZ<kernel>E6shared =
/// internal addrspace(3) global [16 x float] undef`; one of structs zeroed), each use cast to the flat
/// pointer codegen has (inferring address spaces takes the casts away).
pub fn threadgroup_statics(ir: &str) -> Result<String, String> {
    // (in one pass over the module: MLX's have hundreds of these variables)
    let def = regex!(r#"(?m)^@([\w.$]+) = internal global (.*) [^ ,]+, section "msl\.threadgroup", align (\d+)$"#);
    let defs: std::collections::HashMap<String, String> = def.captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    if defs.is_empty() {
        return Ok(ir.to_string());
    }
    // MSL gives a threadgroup variable no initializer: a constructor that runs is one we can't place
    let guards: BTreeSet<&str> = regex!(r"@_ZGV([\w.$]+)").captures_iter(ir).map(|c| c.get(1).unwrap().as_str()).collect();
    if let Some(name) = defs.keys().filter(|n| n.len() > 2 && guards.contains(&n[2..])).min() {
        return Err(format!("threadgroup variable {name} needs a constructor run"));
    }
    // (one of structs zero-initialised: Xcode's are, all 422 in the corpus' iOS 17 modules
    // and probes8 q27c-e, where its 8167 of scalars and vectors are undef)
    let out = replace_all(ir, def, |c: &Captures| {
        let init = if c[2].trim_start_matches(|ch: char| ch == '[' || ch.is_ascii_digit() || ch == ' ' || ch == 'x').starts_with('%') { "zeroinitializer" } else { "undef" };
        format!("@{} = internal addrspace(3) global {} {init}, align {}", &c[1], &c[2], &c[3])
    });
    // each use `<type>* @name`: the variable through a cast to the flat space
    let (mut res, mut pos) = (String::with_capacity(out.len()), 0);
    for c in regex!(r"\* @([\w.$]+)").captures_iter(&out) {
        let (m, name) = (c.get(0).unwrap(), &c[1]);
        let Some(ty) = defs.get(name) else { continue };
        if !out[..m.start()].ends_with(ty.as_str()) {
            continue;
        }
        let start = m.start() - ty.len();
        res.push_str(&out[pos..start]);
        res.push_str(&format!("{ty}* addrspacecast ({ty} addrspace(3)* @{name} to {ty}*)"));
        pos = m.end();
    }
    res.push_str(&out[pos..]);
    Ok(res)
}

/// A null among a flat pointer phi's or select's values whose others all come from one
/// address space (`cond ? (threadgroup int *) p : nullptr`, llama.cpp's fa_vec kernels) is
/// that space's null, as MSL has it: codegen's flat null would leave the pointer flat to
/// infer-address-spaces (null counts as flat), and in the flat space a null check of
/// `p + 8` folds away. As that space's null cast to flat, the inference in the inliner's
/// walk gives the pointer its space where Xcode's AIRConditionalAddressSpace does
/// (probes/p56_select_null).
pub fn conditional_address_spaces(ir: &str) -> String {
    map_functions(ir, |f| {
        let space_of = |v: &str| address_space_of(f, v, 0);
        let phi = regex!(r"(?m)^(\s+%[\w.]+ = phi )(.+)\* (\[.*\])$");
        let f = replace_all(f, phi, |c: &Captures| {
            let ty = &c[2];
            let incoming: Vec<String> = regex!(r"\[ ([^,\]]+), %[\w.]+ \]").captures_iter(&c[3]).map(|k| k[1].to_string()).collect();
            let spaces: BTreeSet<Option<String>> = incoming.iter().filter(|v| *v != "null").map(|v| space_of(v)).collect();
            match (ty.contains("addrspace"), incoming.iter().any(|v| v == "null"), spaces.iter().next()) {
                (false, true, Some(Some(n))) if spaces.len() == 1 => {
                    format!("{}{ty}* {}", &c[1], c[3].replace("[ null,", &format!("[ addrspacecast ({ty} addrspace({n})* null to {ty}*),")))
                }
                _ => c[0].to_string(),
            }
        });
        // and a comparison of such a pointer with null (`p != nullptr`) is made in that space, as
        // Xcode's front end makes it: flat, `p + 8 != null` would fold before the spaces are inferred
        let icmp = regex!(r"(?m)^(\s+)(%[\w.]+) = icmp (eq|ne) (.+)\* (%[\w.]+), null$");
        let f = replace_all(&f, icmp, |c: &Captures| match (c[4].contains("addrspace"), space_of(&c[5])) {
            (false, Some(n)) => {
                let (ind, name, op, ty, v) = (&c[1], &c[2], &c[3], &c[4], &c[5]);
                format!("{ind}{name}.as = addrspacecast {ty}* {v} to {ty} addrspace({n})*\n{ind}{name} = icmp {op} {ty} addrspace({n})* {name}.as, null")
            }
            _ => c[0].to_string(),
        });
        let select = regex!(r"(?m)^(\s+%[\w.]+ = select (?:[a-z]+ )*i1 [^,]+, )(.+)\* (%[\w.]+|null), (.+)\* (%[\w.]+|null)$");
        replace_all(&f, select, |c: &Captures| {
            let (ty, a, b) = (&c[2], &c[3], &c[5]);
            let other = if a == "null" { b } else { a };
            match (ty.contains("addrspace") || ty != &c[4] || (a == "null") == (b == "null"), space_of(other)) {
                (false, Some(n)) => {
                    let null = format!("addrspacecast ({ty} addrspace({n})* null to {ty}*)");
                    let (a, b) = if a == "null" { (null.as_str(), b) } else { (a, null.as_str()) };
                    format!("{}{ty}* {a}, {ty}* {b}", &c[1])
                }
                _ => c[0].to_string(),
            }
        })
    })
}

/// Xcode's frontend freezes the value a SIMD-group or quad-group function moves
/// between threads (shuffles and broadcasts; not reductions or scans) before
/// the call. clang 15's C++ has no freeze; inside our stdlib's wrapper it would
/// freeze a `noundef` parameter, which instcombine drops, so it goes in once
/// the wrappers are inlined.
pub fn freeze_moved_values(ir: &str) -> String {
    let n = std::cell::Cell::new(0);
    replace_all(ir, regex!(r#"(?m)^(\s*)((?:%[\w.]+ = )?(?:tail )?call .*? @"?air\.(?:simd|quad)_(?:shuffle|broadcast)\w*\.[\w.]+"?)\((.*)\)(.*)$"#), |c| {
        let mut args = split_args(&c[3]);
        let Some(first) = args.first().cloned() else { return c[0].to_string() };
        let Some((head, value)) = first.rsplit_once(' ') else { return c[0].to_string() };
        let ty = regex!(r" (?:noundef|zeroext|signext)\b").replace_all(head, "");
        n.set(n.get() + 1);
        let frozen = format!("%__fz{}", n.get());
        args[0] = format!("{head} {frozen}");
        format!("{ind}{frozen} = freeze {ty} {value}\n{ind}{}({}){}", &c[2], args.join(", "), &c[4], ind = &c[1])
    })
}

/// A collapsed function (instances that differ only in an address space, one function flat; mangle::collapsed_instances)
/// split back into its instances, as Xcode has them, so that each is inlined or not as Xcode's is: each call whose
/// every pointer argument's space is certain (traced back through GEPs and bitcasts, and phis and selects whose
/// sources all agree, to an alloca: thread, or a cast from a space) and matches exactly one instance calls a clone
/// for it, named so that the final renames give it Xcode's name; any other call stays on the shared flat function.
/// Run once infer-address-spaces has typed what it can, before the inliner's walk. Returns the clones' renames.
pub fn split_collapsed(ir: &str, groups: &std::collections::HashMap<String, Vec<crate::mangle::Xcode>>) -> (String, std::collections::HashMap<String, String>) {
    let mut renames = std::collections::HashMap::new();
    if groups.is_empty() {
        return (ir.to_string(), renames);
    }
    // each group's pointer parameters, and its instances' spaces for them (thread 0), where they're all distinct
    let mut plans: std::collections::HashMap<String, (Vec<usize>, Vec<(String, Vec<u32>)>)> = Default::default();
    for (f, insts) in groups {
        let Some(c) = Regex::new(&format!(r#"(?m)^define [^\n]*@{}\((.*)\)[^\n]*\{{$"#, regex::escape(f))).unwrap().captures(ir) else { continue };
        let params = split_args(&c[1]);
        let ptrs: Vec<usize> = params.iter().enumerate().filter(|(_, p)| crate::abi::parts(p).0.ends_with('*')).map(|(i, _)| i).collect();
        if ptrs.is_empty() || insts.iter().any(|x| x.spaces.len() != params.len()) {
            continue;
        }
        let spaces: Vec<(String, Vec<u32>)> = insts.iter().map(|x| (x.name.clone(), ptrs.iter().map(|&i| match x.spaces[i] { Some(n @ 1..=3) => n, _ => 0 }).collect())).collect();
        let distinct: BTreeSet<&Vec<u32>> = spaces.iter().map(|(_, v)| v).collect();
        if distinct.len() == spaces.len() {
            plans.insert(f.clone(), (ptrs, spaces));
        }
    }
    let (mut routed, mut unrouted, mut cast_n) = (0, 0, 0usize);
    let mut used: BTreeSet<(String, usize)> = BTreeSet::new();
    let out = crate::text::map_functions(ir, |body| {
        if !plans.keys().any(|f| body.contains(&format!("@{f}("))) {
            return body.to_string();
        }
        let defs: std::collections::HashMap<&str, &str> = regex!(r"(?m)^\s+(%[\w.]+) = (.*)$").captures_iter(body).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
        fn root(v: &str, defs: &std::collections::HashMap<&str, &str>, depth: usize) -> Option<u32> {
            let v = v.trim();
            if depth > 16 {
                return None;
            }
            if !v.starts_with('%') {
                // a constant: a global's address cast from its space (or an element's of it)
                return regex!(r"addrspacecast \([^()]*? addrspace\((\d)\)\*").captures(v).and_then(|c| c[1].parse().ok());
            }
            let d = defs.get(v)?;
            if let Some(c) = regex!(r"^addrspacecast [^,]*? addrspace\((\d)\)\* %[\w.]+ to ").captures(d) {
                return c[1].parse().ok();
            }
            if d.starts_with("alloca ") {
                return Some(0);
            }
            if let Some(c) = regex!(r"^(?:getelementptr(?: inbounds)? [^,]+, |bitcast )(.*)$").captures(d) {
                let base = split_args(&c[1]).into_iter().next()?;
                return root(&crate::abi::parts(&base).2, defs, depth + 1);
            }
            let sources: Vec<String> = if let Some(c) = regex!(r"^phi [^\[]+ (.*)$").captures(d) {
                regex!(r"\[ ([^,]+), %[\w.]+ \]").captures_iter(&c[1]).map(|x| x[1].to_string()).collect()
            } else if let Some(c) = regex!(r"^select (?:[a-z ]+ )?i1 [^,]+, (.*)$").captures(d) {
                split_args(&c[1]).iter().map(|a| crate::abi::parts(a).2).collect()
            } else {
                return None;
            };
            let roots: Vec<Option<u32>> = sources.iter().map(|x| root(x, defs, depth + 1)).collect();
            match roots.first() {
                Some(Some(r)) if roots.iter().all(|x| *x == Some(*r)) => Some(*r),
                _ => None,
            }
        }
        let call = regex!(r#"(?m)^(\s*(?:%[\w.]+ = )?(?:tail )?call [^@\n]*@)("?[\w.$]+"?)\((.*)\)(.*)$"#);
        replace_all(body, call, |c| {
            let Some((ptrs, spaces)) = plans.get(&c[2]) else { return c[0].to_string() };
            let args = split_args(&c[3]);
            let got: Vec<Option<u32>> = ptrs.iter().map(|&i| args.get(i).and_then(|a| root(&crate::abi::parts(a).2, &defs, 0))).collect();
            // every pointer argument's space certain, and exactly one instance with all of them
            let matches: Vec<usize> = if got.iter().all(|g| g.is_some()) { spaces.iter().enumerate().filter(|(_, (_, v))| v.iter().zip(&got).all(|(a, b)| Some(*a) == *b)).map(|(k, _)| k).collect() } else { vec![] };
            if matches.len() != 1 {
                unrouted += 1;
                return c[0].to_string();
            }
            routed += 1;
            used.insert((c[2].to_string(), matches[0]));
            // the arguments in the instance's spaces (each proven above), as its clone takes them
            let ind = &c[1][..c[1].len() - c[1].trim_start().len()];
            let mut pre = String::new();
            let mut new_args = args.clone();
            for (j, &i) in ptrs.iter().enumerate() {
                let n = spaces[matches[0]].1[j];
                if n == 0 {
                    continue;
                }
                let (ty, attrs, v) = crate::abi::parts(&args[i]);
                let elem = &ty[..ty.len() - 1];
                cast_n += 1;
                pre += &format!("{ind}%__sc{cast_n} = addrspacecast {ty} {v} to {elem} addrspace({n})*\n");
                new_args[i] = format!("{elem} addrspace({n})* {}%__sc{cast_n}", if attrs.is_empty() { String::new() } else { format!("{} ", attrs.trim()) });
            }
            format!("{pre}{}{}.__inst{}({}){}", &c[1], &c[2], matches[0], new_args.join(", "), &c[4])
        })
    });
    // the clones, after their function
    let mut out = out;
    for (f, k) in &used {
        let Some(m) = Regex::new(&format!(r#"(?ms)^define [^\n]*@{}\(.*?^\}}\n"#, regex::escape(f))).unwrap().find(&out).map(|m| (m.start(), m.end())) else { continue };
        let text = out[m.0..m.1].to_string();
        let head_end = text.find('\n').unwrap();
        let mut head = text[..head_end].replacen(&format!("@{f}("), &format!("@{f}.__inst{k}("), 1).replace(" comdat ", " ").replace(" comdat{", "{");
        // the instance's parameters in its spaces, each cast back to flat first thing (as abi.rs has Xcode's)
        let (ptrs, spaces) = &plans[f];
        let mut prologue = String::new();
        if let Some(pc) = Regex::new(&format!(r#"@{}\.__inst{}\((.*)\)"#, regex::escape(f), k)).unwrap().captures(&head.clone()) {
            let mut params = split_args(&pc[1]);
            for (j, &i) in ptrs.iter().enumerate() {
                let n = spaces[*k].1[j];
                let (ty, attrs, v) = crate::abi::parts(&params[i]);
                if n == 0 || !regex!(r"^%[A-Za-z_.$][\w.$]*$").is_match(&v) {
                    continue;
                }
                let elem = &ty[..ty.len() - 1];
                params[i] = format!("{elem} addrspace({n})* {}{v}.sc", if attrs.is_empty() { String::new() } else { format!("{} ", attrs.trim()) });
                prologue += &format!("  {v} = addrspacecast {elem} addrspace({n})* {v}.sc to {ty}\n");
            }
            head = head.replacen(&pc[1], &params.join(", "), 1);
        }
        let rest = &text[head_end + 1..];
        // after the entry block's label, if it has one
        let (label, body) = match rest.split_once('\n') {
            Some((l, b)) if l.trim_end().ends_with(':') && !l.starts_with(' ') => (format!("{l}\n"), b.to_string()),
            _ => (String::new(), rest.to_string()),
        };
        let clone = format!("\n{head}\n{label}{prologue}{body}");
        out.insert_str(m.1, &clone);
        renames.insert(format!("{f}.__inst{k}"), plans[f].1[*k].0.clone());
    }
    if std::env::var_os("APPLECROSS_METAL_FIELD_LOG").is_some() {
        eprintln!("split_collapsed: {} groups, {routed} calls routed to {} clones, {unrouted} left on the shared function", plans.len(), used.len());
    }
    (out, renames)
}

/// A parameter that is a thread pointer to pointers in a space (`device const ushort * const x[N]`, an array
/// parameter, decayed), as Xcode has it: `i16 addrspace(1)**`, its loads in the space, and the local arrays its
/// callers pass it holding pointers in the space too (local_pointer_arrays leaves an array passed to a call
/// flat). Only where the parameter's every use and every caller's array are followed (GEPs, loads, stores,
/// lifetime markers, and calls to parameters retyped so): a pointer whose type alone changed would be read
/// in the wrong space. Run once SROA has made the parameters SSA values, before the inliner's walk.
pub fn pointer_array_params(ir: &str, user: &std::collections::HashMap<String, crate::mangle::Xcode>) -> String {
    // the functions' texts, by name
    let mut order: Vec<String> = Vec::new();
    let mut texts: std::collections::HashMap<String, String> = Default::default();
    map_functions(ir, |f| {
        if let Some(c) = regex!(r#"^define [^@]*@("?[\w.$]+"?)\("#).captures(f) {
            order.push(c[1].to_string());
            texts.insert(c[1].to_string(), f.to_string());
        }
        f.to_string()
    });
    // candidate parameters: (function, IR argument index) -> (param value, elem, new)
    let mut cands: std::collections::BTreeMap<(String, usize), (String, String, String)> = Default::default();
    for (f, x) in user {
        if !x.inner.iter().any(Option::is_some) {
            continue;
        }
        let Some(text) = texts.get(f) else { continue };
        let Some(c) = regex!(r#"^define [^\n]*?@"?[\w.$]+"?\((.*)\)[^\n]*\{"#).captures(text) else { continue };
        let params: Vec<String> = split_args(&c[1]);
        let named: Vec<(usize, String)> = params.iter().enumerate().filter(|(_, p)| crate::abi::parts(p).2 != "%this").map(|(i, p)| (i, p.clone())).collect();
        if named.len() != x.inner.len() {
            continue;
        }
        for ((i, p), inner) in named.iter().zip(&x.inner) {
            let Some(n) = inner else { continue };
            let (ty, _, v) = crate::abi::parts(p);
            let Some(elem) = ty.strip_suffix('*') else { continue };
            if !elem.ends_with('*') || elem.matches('*').count() != 1 || elem.contains("addrspace") || elem.contains('(') {
                continue;
            }
            cands.insert((f.clone(), *i), (v, elem.to_string(), format!("{} addrspace({n})*", &elem[..elem.len() - 1])));
        }
    }
    // to a fixed point: drop a parameter whose body or any caller's array can't follow
    loop {
        let allowed: BTreeSet<(String, usize)> = cands.keys().cloned().collect();
        let mut work = texts.clone();
        let mut failed: Option<(String, usize)> = None;
        'cands: for ((f, i), (v, elem, new)) in &cands {
            // the parameter in its body, and its type in the definition
            let Some(body) = work.get(f).cloned() else { failed = Some((f.clone(), *i)); break };
            let Some(mut g) = retype_pointer_array(&body, v.trim_start_matches('%'), elem, new, &allowed) else { failed = Some((f.clone(), *i)); break };
            let head_end = g.find('\n').unwrap_or(g.len());
            let fixed = {
                let mut ps = split_args(&regex!(r#"\((.*)\)"#).captures(&g[..head_end]).map(|c| c[1].to_string()).unwrap_or_default());
                if let Some(p) = ps.get_mut(*i) {
                    let (_, attrs, value) = crate::abi::parts(p);
                    *p = format!("{new}* {}{value}", if attrs.is_empty() { String::new() } else { format!("{} ", attrs.trim()) });
                }
                ps.join(", ")
            };
            let open = g[..head_end].find('(').unwrap();
            let close = g[..head_end].rfind(')').unwrap();
            g = format!("{}{}{}", &g[..open + 1], fixed, &g[close..]);
            work.insert(f.clone(), g);
            // each caller's local array passed to it
            for name in &order {
                let text = work[name].clone();
                if !text.contains(&format!("@{f}(")) {
                    continue;
                }
                let defs: std::collections::HashMap<String, String> = regex!(r"(?m)^\s+(%[\w.]+) = (.*)$").captures_iter(&text).map(|c| (c[1].to_string(), c[2].to_string())).collect();
                let mut arrays: BTreeSet<String> = BTreeSet::new();
                for c in regex!(r#"(?m)^\s*(?:%[\w.]+ = )?(?:tail )?call [^@\n]*@("?[\w.$]+"?)\((.*)\)"#).captures_iter(&text) {
                    if &c[1] != f.as_str() {
                        continue;
                    }
                    let Some(a) = split_args(&c[2]).get(*i).map(|a| crate::abi::parts(a).2) else { failed = Some((f.clone(), *i)); break 'cands };
                    if a.starts_with('%') && name == f && &a == v {
                        continue;
                    }
                    // back through GEPs to the alloca
                    let mut cur = a.clone();
                    let root = loop {
                        let Some(d) = defs.get(&cur) else { break None };
                        if d.starts_with("alloca ") {
                            break Some(cur.clone());
                        }
                        let Some(g2) = regex!(r"^getelementptr inbounds [^,]+, (.*)$").captures(d) else { break None };
                        cur = crate::abi::parts(&split_args(&g2[1])[0]).2;
                    };
                    match root {
                        Some(r) => {
                            arrays.insert(r);
                        }
                        None => {
                            // another retyped parameter's value passes through as it is
                            if !cands.iter().any(|((cf, _), (cv, _, _))| cf == name && *cv == a) {
                                failed = Some((f.clone(), *i));
                                break 'cands;
                            }
                        }
                    }
                }
                let mut t = text;
                for r in arrays {
                    // (an alloca already retyped by another parameter's pass holds `new` already)
                    if t.contains(&format!("{r} = alloca [")) && t.lines().any(|l| l.contains(&format!("{r} = alloca")) && l.contains(new.as_str())) {
                        continue;
                    }
                    match retype_pointer_array(&t, r.trim_start_matches('%'), elem, new, &allowed) {
                        Some(u) => t = u,
                        None => {
                            failed = Some((f.clone(), *i));
                            break 'cands;
                        }
                    }
                }
                work.insert(name.clone(), t);
            }
        }
        match failed {
            Some(k) => {
                cands.remove(&k);
            }
            None => {
                if std::env::var_os("APPLECROSS_METAL_FIELD_LOG").is_some() {
                    eprintln!("pointer_array_params: {} parameters retyped", cands.len());
                }
                if cands.is_empty() {
                    return ir.to_string();
                }
                return map_functions(ir, |f| match regex!(r#"^define [^@]*@("?[\w.$]+"?)\("#).captures(f) {
                    Some(c) => work.get(&c[1]).cloned().unwrap_or_else(|| f.to_string()),
                    None => f.to_string(),
                });
            }
        }
    }
}

/// Calls to air.* functions through sret become direct calls whose result is stored.
pub fn direct_returns(ir: &str) -> String {
    let ir = replace_all(ir, regex!(r#"declare (?:dso_local )?(?:spir_func )?void (@"?air\.[\w.]+"?)\((%"?struct\.[\w:.]*__ret_\w+"?\*) sret\([^)]*\)(?: align \d+)?(?:, )?"#), |c| {
        format!("declare {} {}(", return_type(&c[2]).unwrap_or("void"), &c[1])
    });
    let n = std::cell::Cell::new(0);
    replace_all(&ir, regex!(r#"(?m)^(\s*)(?:tail )?call (?:spir_func )?void (@"?air\.[\w.]+"?)\((%"?struct\.[\w:.]*__ret_\w+"?\*) sret\([^)]*\)(?: align \d+)? (%[\w.]+)(?:, )?(.*)$"#), |c| {
        n.set(n.get() + 1);
        let k = n.get();
        let t = return_type(&c[3]).unwrap_or("void");
        let ind = &c[1];
        format!(
            "{ind}%__ret{k} = call {t} {}({}\n{ind}%__retp{k} = bitcast {} {} to {t}*\n{ind}store {t} %__ret{k}, {t}* %__retp{k}",
            &c[2], &c[5], &c[3], &c[4]
        )
    })
}

/// spir64 returns the packed output struct through sret; AIR returns it directly.
/// Runs on instnamer'd IR, so dropping the sret parameter renumbers nothing.
pub fn direct_struct_returns(ir: &str, types: &Types, functions: &[Function]) -> Result<String, String> {
    let mut ir = ir.to_string();
    for f in functions {
        if types.ret_fields(f).is_none() {
            continue;
        }
        let pat = Regex::new(&format!(
            r#"(?m)^define (?:dso_local )?(?:spir_func )?void @{n}\((%"?struct\.[^*]*__ret_{n}"?)\* noalias sret\([^)]*\) align (\d+) (%[\w.]+)(?:, )?(.*)$"#,
            n = regex::escape(&f.name)
        ))
        .unwrap();
        let c = pat.captures(&ir).ok_or_else(|| format!("no sret entry for {}", f.name))?;
        let (sty, align, sret, rest) = (c[1].to_string(), c[2].to_string(), c[3].to_string(), c[4].to_string());
        let start = c.get(0).unwrap().start();
        let tre = Regex::new(&format!(r"(?m)^{} = type <?(\{{.*\}})>?$", regex::escape(&sty))).unwrap();
        let lit = format!("<{}>", &tre.captures(&ir).ok_or("no return struct type")?[1]);
        let line_end = start + ir[start..].find('\n').unwrap();
        let end = start + ir[start..].find("\n}\n").unwrap();
        let mut body = replace_all(&ir[line_end..end], regex!(r"(?m)^(\s*)ret void$"), |r| {
            let i = &r[1];
            format!("{i}%__rv.p = bitcast {sty}* {sret} to {lit}*\n{i}%__rv = load {lit}, {lit}* %__rv.p, align {align}\n{i}ret {lit} %__rv")
        });
        let alloca = format!("\n  {sret} = alloca {sty}, align {align}");
        body = match regex!(r"^\n([\w.]+:[^\n]*)").captures(&body) {
            Some(lm) => {
                let l = lm.get(0).unwrap().end();
                format!("\n{}{}{}", &lm[1], alloca, &body[l..])
            }
            None => alloca + &body,
        };
        ir = format!("{}define {lit} @{}({rest}{body}{}", &ir[..start], f.name, &ir[end..]);
    }
    Ok(ir)
}

/// (index, name, LLVM type) of each function constant the module declares.
pub type ConstantEntry = (u32, String, String);

/// Give function constants AIR's shape: initializer globals, static init.
pub fn function_constants(ir: &str) -> (String, Vec<ConstantEntry>) {
    let mut ir = ir.to_string();
    let mut entries = Vec::new();
    let caps: Vec<(String, u32, String, String, String)> = regex!(r"(?m)^@__msl_fcinit_(\d+)_(\w+) = external (?:dso_local )?addrspace\(2\) global (.*?), align (\d+)$")
        .captures_iter(&ir)
        .map(|c| (c[0].to_string(), c[1].parse().unwrap(), c[2].to_string(), c[3].to_string(), c[4].to_string()))
        .collect();
    for (whole, idx, name, lty, align) in caps {
        ir = ir.replace(
            &whole,
            &format!("@__msl_fcinit_{idx}_{name} = linkonce_odr hidden addrspace(2) externally_initialized constant {lty} undef, section \"air.fc_initializer\", align {align}"),
        );
        entries.push((idx, name, lty));
    }
    if !entries.is_empty() {
        ir = replace_all(&ir, regex!(r"(?m)^(define internal (?:spir_func )?void @_GLOBAL__sub_I_[^{]*?)(\s*\{)$"), |c| format!("{} section \"air.static_init\"{}", &c[1], &c[2]));
        for (_, name, _) in &entries {
            // `_ZL<n><name>` at file scope, `_ZN…L<n><name>E` in a namespace (MetalPetal's)
            let re = Regex::new(&format!(r"(?m)^(@_Z(?:L{0}{1}|N\w*?L{0}{1}E) = internal (?:unnamed_addr )?addrspace\(2\) global (?:<[^>]*>|\[[^\]]*\]|\S+)) .*?(, align \d+)$", name.len(), regex::escape(name))).unwrap();
            ir = replace_all(&ir, &re, |c| format!("{} undef{}", &c[1], &c[2]));
        }
    }
    (ir, entries)
}

/// The predicates of arguments bound on a function constant (rewrite's `__msl_fcpred_K`) as Xcode
/// names them, kept (with their static initializer's stores) by `llvm.compiler.used`: probe q58, 2026-12-21.
pub fn fc_predicates(ir: &str) -> String {
    let re = regex!(r"@_ZL\d+__msl_fcpred_(\d+)\b");
    if !re.is_match(ir) {
        return ir.to_string();
    }
    let ir = re.replace_all(ir, "@__metal_implicit_fc_pred_$1").to_string();
    // (Xcode's stores to them carry no TBAA)
    let ir = regex!(r"(store [^\n]*@__metal_implicit_fc_pred_\d+, align \d+), !tbaa ![0-9]+").replace_all(&ir, "$1").to_string();
    let preds: Vec<String> = regex!(r"(?m)^@(__metal_implicit_fc_pred_\d+) = ").captures_iter(&ir).map(|c| c[1].to_string()).collect();
    let used = format!(
        "@llvm.compiler.used = appending global [{} x i8*] [{}], section \"llvm.metadata\"\n",
        preds.len(),
        preds.iter().map(|p| format!("i8* addrspacecast (i8 addrspace(2)* @{p} to i8*)")).collect::<Vec<_>>().join(", ")
    );
    // after the module's last global
    let at = regex!(r"(?m)^@[^\n]*\n").find_iter(&ir).last().map(|m| m.end()).unwrap_or(0);
    let mut ir = ir;
    ir.insert_str(at, &used);
    ir
}

/// The predicates' intrinsic declared after the first entry point with a predicated argument
/// (`preds`: those entry points), as Xcode's front end declares it: probe q58, 2026-12-21.
pub fn predicate_declaration(ir: &str, preds: &[String]) -> String {
    let decl = regex!(r"(?m)^(?:; Function Attrs: [^\n]*\n)?declare [^\n]*@air\.normalize_function_constant_predicate\.i8\([^\n]*\n\n?");
    let Some(d) = decl.find(ir) else { return ir.to_string() };
    let text = d.as_str().trim_end_matches('\n').to_string() + "\n";
    let mut rest = ir.to_string();
    rest.replace_range(d.range(), "");
    let fns = crate::text::functions(&rest);
    let name_of = |s: usize| regex!(r#"^define [^@\n]*@("?[\w.$]+"?)\("#).captures(&rest[s..]).map(|c| c[1].trim_matches('"').to_string()).unwrap_or_default();
    let Some(&(_, e)) = fns.iter().find(|(s, _)| preds.contains(&name_of(*s))) else { return ir.to_string() };
    // (e: the function's end, its closing brace's line)
    let at = rest[e..].find('\n').map_or(rest.len(), |p| e + p + 1);
    rest.insert_str(at, &format!("\n{text}"));
    rest
}

/// A static initializer that sets argument predicates is neither `writeonly` nor `norecurse` in
/// Xcode's output (whether or not its loads of the constants were forwarded): every such initializer
/// of the corpus's references, 2026-12-21; those setting none are both, as ours.
pub fn predicate_init_attrs(ir: &str) -> String {
    let Some(f) = crate::text::functions(ir).into_iter().find(|(s, e)| ir[*s..*e].contains("section \"air.static_init\"") && ir[*s..*e].contains("@__metal_implicit_fc_pred_")) else { return ir.to_string() };
    let Some(c) = regex!(r"^define [^\n]*\) #(\d+) ").captures(&ir[f.0..f.1]) else { return ir.to_string() };
    let group = c[1].to_string();
    let Some(def) = Regex::new(&format!(r"(?m)^attributes #{group} = \{{ (.*) \}}$")).unwrap().captures(ir).map(|c| c[1].to_string()) else { return ir.to_string() };
    // (split at spaces outside quotes)
    let mut all: Vec<String> = vec![String::new()];
    let mut quoted = false;
    for ch in def.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                all.last_mut().unwrap().push(ch);
            }
            ' ' if !quoted => all.push(String::new()),
            _ => all.last_mut().unwrap().push(ch),
        }
    }
    let kept: Vec<&str> = all.iter().map(String::as_str).filter(|a| !a.is_empty() && *a != "writeonly" && *a != "norecurse").collect();
    if kept.len() == all.iter().filter(|a| !a.is_empty()).count() {
        return ir.to_string();
    }
    // its own group (others may share this one)
    let next = regex!(r"(?m)^attributes #(\d+) = ").captures_iter(ir).filter_map(|c| c[1].parse::<u32>().ok()).max().map_or(0, |m| m + 1);
    let head_end = f.0 + ir[f.0..].find('\n').unwrap_or(f.1 - f.0);
    let head = ir[f.0..head_end].replacen(&format!(") #{group} "), &format!(") #{next} "), 1);
    let mut out = format!("{}{}{}", &ir[..f.0], head, &ir[head_end..]);
    // (its attributes comment, if any)
    if let Some(p) = out[..f.0].rfind("; Function Attrs: ").filter(|p| !out[*p..f.0].trim_end().contains('\n')) {
        let line_end = p + out[p..].find('\n').unwrap();
        let attrs: Vec<&str> = out[p + 18..line_end].split(' ').filter(|a| *a != "writeonly" && *a != "norecurse").collect();
        let line = format!("; Function Attrs: {}", attrs.join(" "));
        out.replace_range(p..line_end, &line);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out += &format!("attributes #{next} = {{ {} }}\n", kept.join(" "));
    out
}

/// The function constants' globals in Xcode's order: each constant (in the source's order)
/// with its initializer right after it, and after them the program-scope constants the
/// static initializer sets (`has_opt = is_function_constant_defined(...)`).
pub fn order_constants(ir: &str, order: &[String]) -> String {
    let lines: Vec<&str> = ir.lines().collect();
    let global = |l: &str| regex!(r#"^@("?[\w.$]+"?) = "#).captures(l).map(|c| c[1].to_string());
    let set_by_init: BTreeSet<String> = regex!(r#"(?ms)^define [^\n]*@(?:_GLOBAL__sub_I_|__cxx_global_var_init)[^\n]*\{\n(.*?)\n\}"#)
        .captures_iter(ir)
        .flat_map(|c| regex!(r"\bstore [^,]+, [^,]*\* @([\w.$]+)").captures_iter(&c[1]).map(|s| s[1].to_string()).collect::<Vec<_>>())
        .collect();
    let mut block = Vec::new();
    for name in order {
        // its global: `_ZL<n><name>`, or `_ZN…L<n><name>E` in a namespace
        let own = Regex::new(&format!(r"^_Z(?:L{0}{1}|N\w*?L{0}{1}E)$", name.len(), regex::escape(name))).unwrap();
        for l in &lines {
            if global(l).is_some_and(|g| own.is_match(&g)) {
                block.push(*l);
            }
        }
        for l in &lines {
            if global(l).is_some_and(|g| regex!(r"^__msl_fcinit_\d+_(\w+)$").captures(&g).is_some_and(|c| &c[1] == name)) {
                block.push(*l);
            }
        }
    }
    let mut late: Vec<&str> = lines.iter().copied().filter(|l| global(l).is_some_and(|g| set_by_init.contains(&g) && !block.contains(l))).collect();
    // the arguments' predicates first (probe q58, 2026-12-21)
    late.sort_by_key(|l| !l.starts_with("@__metal_implicit_fc_pred_"));
    if block.is_empty() {
        return ir.to_string();
    }
    let Some(first) = lines.iter().position(|l| block.contains(l) || late.contains(l)) else { return ir.to_string() };
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if i == first {
            out.extend(&block);
            out.extend(&late);
        }
        if !block.contains(l) && !late.contains(l) {
            out.push(l);
        }
    }
    let ir = out.join("\n") + if ir.ends_with('\n') { "\n" } else { "" };
    static_inits_last(&ir)
}

/// The program-scope constants' initialisers (`__cxx_global_var_init`), and what only they
/// call, just before the static initializer that runs them: Xcode's front end emits them
/// after the file, so what they call (`air.is_function_constant_defined`) is declared last.
fn static_inits_last(ir: &str) -> String {
    let fns = crate::text::functions(ir);
    let name_of = |s: usize| regex!(r#"^define [^@\n]*@("?[\w.$]+"?)\("#).captures(&ir[s..]).map(|c| c[1].to_string()).unwrap_or_default();
    let Some(&(ss, _)) = fns.iter().find(|(s, _)| name_of(*s).starts_with("_GLOBAL__sub_I_")) else { return ir.to_string() };
    let inits: Vec<(usize, usize)> = fns.iter().copied().filter(|(s, _)| name_of(*s).starts_with("__cxx_global_var_init")).collect();
    if inits.is_empty() || inits.iter().any(|(s, _)| *s > ss) {
        return ir.to_string();
    }
    let init_text: String = inits.iter().map(|(s, e)| &ir[*s..*e]).collect();
    // declarations only the initialisers call
    let mut rest = ir.to_string();
    for (s, e) in inits.iter().rev() {
        rest.replace_range(*s..*e, "");
    }
    let mut decls = Vec::new();
    for c in regex!(r#"(?m)^(?:; Function Attrs: [^\n]*\n)?declare [^@\n]*@("?[\w.$]+"?)\([^\n]*\n"#).captures_iter(ir) {
        let used = Regex::new(&format!(r"@{}\(", regex::escape(&c[1]))).unwrap();
        if used.is_match(&init_text) && used.find_iter(&rest).count() == 1 {
            decls.push(c[0].to_string());
        }
    }
    for d in &decls {
        rest = rest.replacen(d.as_str(), "", 1);
    }
    let at = rest.find("define").and_then(|_| {
        let s = crate::text::functions(&rest).into_iter().find(|(s, _)| regex!(r#"^define [^@\n]*@_GLOBAL__sub_I_"#).is_match(&rest[*s..]))?.0;
        Some(rest[..s].rfind("\n; Function Attrs:").filter(|p| !rest[p + 1..s].contains("\n\n")).map_or(s, |p| p + 1))
    });
    let Some(at) = at else { return ir.to_string() };
    let moved: String = inits.iter().map(|(s, e)| format!("{}\n\n", &ir[*s..*e])).collect::<String>() + &decls.iter().map(|d| format!("{d}\n")).collect::<String>();
    rest.insert_str(at, &moved);
    rest
}

/// Define the constexpr samplers' state words: one global per distinct state, as
/// Xcode defines them (the first sampler with a state stands for the others).
pub fn samplers(ir: &str, words: &[u64], air: (u32, u32)) -> String {
    let first: Vec<usize> = words.iter().enumerate().map(|(k, w)| words.iter().position(|x| x == w).unwrap_or(k)).collect();
    let ir = regex!(r"(?m)^@__msl_sampler_(\d+) = external [^\n]*\n").replace_all(ir, |c: &Captures| match c[1].parse::<usize>() {
        Ok(k) if first.get(k).is_some_and(|f| *f != k) => String::new(),
        _ => c[0].to_string(),
    });
    let mut ir = regex!(r"@__msl_sampler_(\d+)\b").replace_all(&ir, |c: &Captures| match c[1].parse::<usize>() {
        Ok(k) => format!("@__msl_sampler_{}", first.get(k).copied().unwrap_or(k)),
        _ => c[0].to_string(),
    }).to_string();
    for (k, w) in words.iter().enumerate() {
        if first[k] != k {
            continue;
        }
        let init = if air >= (2, 7) { format!("[2 x i64] [i64 {}, i64 0]", *w as i64) } else { format!("i64 {}", (*w | 1 << 63) as i64) };
        let re = Regex::new(&format!(r"(?m)^@__msl_sampler_{k} = external (?:dso_local )?addrspace\(2\) global .*$")).unwrap();
        ir = replace_all(&ir, &re, |_| format!("@__msl_sampler_{k} = internal addrspace(2) constant {init}, align 8"));
    }
    ir
}

fn global_type(rest: &str) -> &str {
    let mut depth = 0i32;
    for (i, ch) in rest.char_indices() {
        match ch {
            '<' | '[' | '{' | '(' => depth += 1,
            '>' | ']' | '}' | ')' => depth -= 1,
            ' ' if depth == 0 => return &rest[..i],
            _ => {}
        }
    }
    rest
}

/// A constant clang gives weak_odr linkage: a definition the source wrote at program scope for a template's
/// static member (`constant constexpr const float WinogradTransforms<6, 3, 8>::wt_transform[8][8];` in MLX's
/// conv.metal), so a program-scope constant: external (no weak_odr, no comdat), as Xcode has it (whose output has
/// no weak_odr global at all); prepare_flat then puts it in address space 2. A member defined in its class alone
/// stays linkonce_odr, in no address space, as Xcode's are.
pub fn member_constants(ir: &str) -> String {
    replace_all(ir, regex!(r#"(?m)^(@[\w.$]+) = weak_odr (?:dso_local )?((?:local_unnamed_addr |unnamed_addr )?)(constant .*?)(?:, comdat(?:\(\$[\w.$]+\))?)?(, align \d+)$"#), |c| {
        format!("{} = {}{}{}", &c[1], &c[2], &c[3], &c[4])
    })
}

/// Before opt: inline everything into the entry points (address spaces are
/// inferred within one function), and put program-scope constants in address space 2.
pub fn prepare_flat(ir: &str, entries: &[String], stages: &[String]) -> String {
    // (sets and one pass each: per function and per global over the whole module was quadratic on MLX's)
    let entries: std::collections::HashSet<&str> = entries.iter().map(String::as_str).collect();
    let stages: std::collections::HashSet<&str> = stages.iter().map(String::as_str).collect();
    let noinline: BTreeSet<String> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(ir).filter(|a| a[2].split(' ').any(|x| x == "noinline")).map(|a| a[1].to_string()).collect();
    let ir = replace_all(ir, regex!(r"(?m)^(define [^{]*\)[^{#]*)(#\d+)?\s*\{$"), |c| {
        // the user's functions are inlined as Xcode's inliner decides (their stage functions always)
        let name = regex!(r#"@("?[\w.$]+"?)\("#).captures(&c[1]).map(|n| n[1].to_string()).unwrap_or_default();
        let is_entry = entries.contains(name.as_str());
        if crate::abi::is_user(&name) && !stages.contains(name.as_str()) {
            return c[0].to_string();
        }
        // the user's [[noinline]] stays a call
        let noinline = c.get(2).is_some_and(|g| noinline.contains(&g.as_str()[1..]));
        if is_entry || noinline {
            c[0].to_string()
        } else {
            format!("{}alwaysinline {} {{", &c[1], c.get(2).map(|m| m.as_str()).unwrap_or(""))
        }
    });
    let def = regex!(r"(?m)^@([\w.$]+) = ((?:internal |private |dso_local )*)((?:unnamed_addr |local_unnamed_addr )*)(constant|global) (.*?), align (\d+)$");
    let constant = |name: &str, rest: &str| !(name.starts_with("llvm.") || name.starts_with("__msl_") || rest.starts_with("addrspace("));
    let types: std::collections::HashMap<String, String> = def.captures_iter(&ir).filter(|c| constant(&c[1], &c[5])).map(|c| (c[1].to_string(), global_type(&c[5]).to_string())).collect();
    if types.is_empty() {
        return ir;
    }
    let ir = replace_all(&ir, def, |c| {
        if !constant(&c[1], &c[5]) {
            return c[0].to_string();
        }
        format!("@{} = {}{}addrspace(2) {} {}, align {}", &c[1], &c[2], &c[3], &c[4], &c[5], &c[6])
    });
    // each use `<type>*<attributes> @name`: the global through a cast to the flat space
    // (the whole name: `@.str` isn't `@.str.1`'s start)
    let (mut res, mut pos) = (String::with_capacity(ir.len()), 0);
    for c in regex!(r"\*((?: (?:noundef|nonnull|readonly|nocapture|align \d+|dereferenceable\(\d+\)))*) @([\w.$]+)([^\w.$]|$)").captures_iter(&ir) {
        let (m, name) = (c.get(0).unwrap(), &c[2]);
        let Some(ty) = types.get(name) else { continue };
        if !ir[..m.start()].ends_with(ty.as_str()) || m.start() - ty.len() < pos {
            continue;
        }
        let start = m.start() - ty.len();
        res.push_str(&ir[pos..start]);
        res.push_str(&format!("{ty}*{} addrspacecast ({ty} addrspace(2)* @{name} to {ty}*){}", &c[1], &c[3]));
        pos = m.end();
    }
    res.push_str(&ir[pos..]);
    res
}

/// Tag each call to a user's function, and each memcpy, memmove, memset and assume, with the
/// function it's written in (`home` maps our layers around an entry point's body to
/// the entry point), for `nounwind_inlined_calls`: Xcode's inliner marks an inlined
/// copy's or fill's call too, not one left where it was written (probes8 q27a-d).
/// A call already tagged keeps its tag: tagged again before the inliner's walk, a copy
/// the optimiser has made since (SROA's) is at home where it is, as Xcode's inliner sees it.
/// (A copy infer-address-spaces remakes keeps its tag: our opt's llvm-mem-intrinsic-attrs.patch,
/// from metal-clang 15.0.6-bf16.5.)
pub fn tag_user_calls(ir: &str, home: &std::collections::HashMap<String, String>) -> String {
    let defined: BTreeSet<String> = regex!(r#"(?m)^define [^\n]*?@("?[\w.$]+"?)\("#).captures_iter(ir).map(|c| c[1].to_string()).collect();
    map_functions(ir, |f| {
        let Some(name) = regex!(r#"@("?[\w.$]+"?)\("#).captures(f).map(|c| c[1].to_string()) else { return f.to_string() };
        let at = home.get(&name).cloned().unwrap_or(name);
        replace_all(f, regex!(r#"(?m)^(\s+(?:%[\w.]+ = )?(?:tail )?call [^@\n]*@("?[\w.$]+"?)\(.*)$"#), |c| {
            if c[1].contains("!msl.home") {
                c[0].to_string()
            } else if crate::abi::is_user(&c[2]) && defined.contains(&c[2]) || regex!(r"^llvm\.(?:mem(?:cpy|move|set)\.|assume$)").is_match(&c[2]) {
                format!("{}, !msl.home !{{!\"{}\"}}", &c[1], at.trim_matches('"'))
            } else {
                c[0].to_string()
            }
        })
    })
}

/// A non-entry function's flat pointer parameter that every call in the module passes thread memory
/// (a local's alloca, through GEPs and casts, or a parameter so marked; a recursive call passes its
/// own) is marked "air-thread", for our opt's AIR alias analysis: thread memory is no other space's,
/// as in Xcode's, whose `thread` method's `this` is a thread pointer (MLX's LoopedElemToLoc::next:
/// its index and offset, kept in registers across its loop once they can't alias the constant
/// shape and strides it reads, 2026-12-20). Our codegen is flat (a method's `thread` and `device`
/// twins are one definition), so only the calls tell: a function used otherwise than called, or a
/// call passing anything else, leaves the parameter as it is. The marks go after O2, as the explicit
/// thread parameters' do.
pub fn thread_pointer_params(ir: &str, entries: &[String]) -> String {
    struct F {
        params: Vec<(String, String)>,
        body: String,
    }
    let mut fns: std::collections::HashMap<String, F> = Default::default();
    let mut heads: Vec<(String, usize, usize)> = Vec::new();
    for m in regex!(r"(?ms)^define [^\n]*\n.*?^\}").find_iter(ir) {
        let text = m.as_str();
        let head = text.lines().next().unwrap_or("");
        let Some(c) = regex!(r#"@("?[\w.$]+"?)\("#).captures(head) else { continue };
        let name = c[1].trim_matches('"').to_string();
        let open = c.get(0).unwrap().end() - 1;
        let close = balanced(head.as_bytes(), open, b'(', b')');
        let params = split_args(&head[open + 1..close - 1]).iter().map(|p| p.rsplit_once(' ').map(|(t, v)| (t.to_string(), v.to_string())).unwrap_or_default()).collect();
        heads.push((name.clone(), m.start() + open + 1, m.start() + close - 1));
        fns.insert(name, F { params, body: text[head.len()..].to_string() });
    }
    // the candidates: (function, parameter index), a flat pointer not yet marked, of a function only ever called
    let mut thread: BTreeSet<(String, usize)> = BTreeSet::new();
    for (name, f) in &fns {
        if entries.contains(name) {
            continue;
        }
        let uses = Regex::new(&format!(r#"@"?{}"?(?:[^\w.$"]|$)"#, regex::escape(name))).unwrap().find_iter(ir).count();
        let calls = Regex::new(&format!(r#"call [^@\n]*@"?{}"?\("#, regex::escape(name))).unwrap().find_iter(ir).count();
        if calls == 0 || uses != calls + 1 {
            continue;
        }
        for (k, (t, v)) in f.params.iter().enumerate() {
            // a flat pointer: its type (first) directly starred
            let flat = regex!(r#"^(?:%"[^"]*"|%[\w.$]+|\w+)\*(?: |$)"#).is_match(t) || regex!(r#"^(?:%"[^"]*"|%[\w.$]+|\w+)\*$"#).is_match(t);
            if flat && !t.contains("\"air-thread\"") && v.starts_with('%') {
                thread.insert((name.clone(), k));
            }
        }
    }
    // each call's arguments, by callee: (caller, callee, arguments)
    let mut sites: Vec<(String, String, Vec<String>)> = Vec::new();
    for (caller, f) in &fns {
        for l in f.body.lines() {
            let Some(c) = regex!(r#"call [^@]*@("?[\w.$]+"?)\("#).captures(l) else { continue };
            let callee = c[1].trim_matches('"').to_string();
            if !fns.contains_key(&callee) {
                continue;
            }
            let open = c.get(0).unwrap().end() - 1;
            let close = balanced(l.as_bytes(), open, b'(', b')');
            sites.push((caller.clone(), callee, split_args(&l[open + 1..close - 1]).iter().map(|a| a.rsplit_once(' ').map(|(_, v)| v.to_string()).unwrap_or_default()).collect()));
        }
    }
    // whether a value in a function is certainly thread memory, given the marks so far
    fn certain(v: &str, f: &str, fns: &std::collections::HashMap<String, F>, thread: &BTreeSet<(String, usize)>, depth: u32) -> bool {
        let Some(func) = fns.get(f) else { return false };
        if depth > 32 {
            return false;
        }
        if let Some(k) = func.params.iter().position(|(_, p)| p == v) {
            return thread.contains(&(f.to_string(), k)) || func.params[k].0.contains("\"air-thread\"");
        }
        let Some(d) = Regex::new(&format!(r"(?m)^\s+{} = (.*)$", regex::escape(v))).unwrap().captures(&func.body).map(|c| c[1].to_string()) else { return false };
        if d.starts_with("alloca ") {
            return true;
        }
        if let Some(rest) = d.strip_prefix("getelementptr inbounds ").or_else(|| d.strip_prefix("getelementptr ")) {
            let args = split_args(rest);
            let base = args.get(1).and_then(|a| regex!(r#"^(?:%"[^"]*"|%\S+|\w+)\* (%[\w.]+)$"#).captures(a.trim()).map(|c| c[1].to_string()));
            return base.is_some_and(|b| certain(&b, f, fns, thread, depth + 1));
        }
        if let Some(c) = regex!(r#"^bitcast (?:%"[^"]*"|%\S+|\w+)\* (%[\w.]+) to (?:%"[^"]*"|%\S+|\w+)\*$"#).captures(&d) {
            return certain(&c[1], f, fns, thread, depth + 1);
        }
        false
    }
    // the greatest set every call agrees with (a recursion passing its own parameter keeps it)
    loop {
        let mut drop = Vec::new();
        for (callee, k) in &thread {
            for (caller, c, args) in sites.iter().filter(|s| &s.1 == callee) {
                let _ = c;
                if !args.get(*k).is_some_and(|a| certain(a, caller, &fns, &thread, 0)) {
                    drop.push((callee.clone(), *k));
                    break;
                }
            }
        }
        if drop.is_empty() {
            break;
        }
        for d in drop {
            thread.remove(&d);
        }
    }
    if thread.is_empty() {
        return ir.to_string();
    }
    // the marks, in the signatures (from the end, so the offsets hold)
    let mut out = ir.to_string();
    for (name, open, close) in heads.iter().rev() {
        let marked: Vec<usize> = thread.iter().filter(|(n, _)| n == name).map(|(_, k)| *k).collect();
        if marked.is_empty() {
            continue;
        }
        let params = split_args(&out[*open..*close]);
        let new: Vec<String> = params
            .iter()
            .enumerate()
            .map(|(k, p)| if marked.contains(&k) { regex!(r" (%[\w.]+)$").replace(p.trim(), " \"air-thread\" $1").to_string() } else { p.trim().to_string() })
            .collect();
        out.replace_range(*open..*close, &new.join(", "));
    }
    out
}

/// A call inlined from a function that can't unwind can't either: newer
/// LLVMs' inliner marks such calls nounwind (Xcode's does), LLVM 15's doesn't.
/// So a tagged call (`tag_user_calls`) now in a function other than the one
/// it was written in gets nounwind; the tags go.
pub fn nounwind_inlined_calls(ir: &str) -> String {
    let tags: BTreeSet<String> = regex!(r"!msl\.home !(\d+)").captures_iter(ir).map(|c| c[1].to_string()).collect();
    let homes: std::collections::HashMap<String, String> = regex!(r#"(?m)^!(\d+) = !\{!"([^"]*)"\}$"#).captures_iter(ir).filter(|c| tags.contains(&c[1])).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let groups: std::collections::HashMap<String, String> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let mut next = groups.keys().filter_map(|k| k.parse::<usize>().ok()).max().map_or(0, |m| m + 1);
    let mut added: std::collections::BTreeMap<String, usize> = Default::default();
    let ir = map_functions(ir, |f| {
        let name = regex!(r#"@("?[\w.$]+"?)\("#).captures(f).map(|c| c[1].trim_matches('"').to_string()).unwrap_or_default();
        replace_all(f, regex!(r"(?m)^(.*?)(?: #(\d+))?((?:, ![\w.]+ !\d+)*), !msl\.home !(\d+)((?:, ![\w.]+ !\d+)*)$"), |c| {
            let inlined = homes.get(&c[4]).is_some_and(|h| *h != name);
            let group = match c.get(2) {
                Some(g) if inlined && !groups.get(g.as_str()).is_some_and(|a| a.split(' ').any(|x| x == "nounwind")) => {
                    let n = *added.entry(g.as_str().to_string()).or_insert_with(|| {
                        next += 1;
                        next - 1
                    });
                    format!(" #{n}")
                }
                Some(g) => format!(" #{}", g.as_str()),
                None if inlined => " nounwind".to_string(),
                None => String::new(),
            };
            format!("{}{group}{}{}", &c[1], &c[3], &c[5])
        })
    });
    let mut ir = ir;
    for (old, new) in &added {
        let attrs = &groups[old];
        // nounwind goes in LLVM's order: after the enum attributes before it, before the strings
        let words: Vec<&str> = attrs.split(' ').collect();
        let at = words.iter().position(|w| w.starts_with('"') || *w > "nounwind").unwrap_or(words.len());
        let mut w = words.clone();
        w.insert(at, "nounwind");
        ir += &format!("\nattributes #{new} = {{ {} }}", w.join(" "));
    }
    // the tags' nodes go (nothing else refers to them)
    ir = regex!(r#"(?m)^!(\d+) = !\{!"[^"]*"\}\n"#).replace_all(&ir, |c: &Captures| if tags.contains(&c[1]) { String::new() } else { c[0].to_string() }).to_string();
    ir + "\n"
}

/// Follow GEPs, bitcasts and casts back to the address space a flat pointer came from.
pub fn address_space_of(body: &str, v: &str, depth: u32) -> Option<String> {
    if depth > 32 {
        return None;
    }
    if !v.starts_with('%') {
        return global_space(v);
    }
    let re = Regex::new(&format!(r"(?m)^\s*{} = (.*)$", regex::escape(v))).unwrap();
    let rhs = re.captures(body)?[1].to_string();
    // on a constant expression (a threadgroup variable's cast, ir::threadgroup_statics)
    if regex!(r"^(?:getelementptr|bitcast)\b").is_match(&rhs) && !regex!(r"^(?:getelementptr (?:inbounds )?.*?, .*?\*|bitcast .*?\*) %").is_match(&rhs) {
        return global_space(&rhs);
    }
    if let Some(c) = regex!(r"^addrspacecast .*? addrspace\((\d)\)\* (%[\w.]+) to ").captures(&rhs) {
        return Some(c[1].to_string());
    }
    if let Some(c) = regex!(r"^getelementptr (?:inbounds )?.*?, .*?\* (%[\w.]+)").captures(&rhs).or_else(|| regex!(r"^bitcast .*?\* (%[\w.]+) to ").captures(&rhs)) {
        return address_space_of(body, &c[1], depth + 1);
    }
    // a select's values (not its condition), the first whose space is known
    if let Some(c) = regex!(r"^select (?:[a-z]+ )*i1 [^,]+, (.*)$").captures(&rhs) {
        return split_args(&c[1]).iter().find_map(|a| {
            let v = crate::abi::parts(a).2;
            if v.starts_with('%') { address_space_of(body, &v, depth + 1) } else { global_space(&v) }
        });
    }
    if let Some(c) = regex!(r"^phi .*?(%[\w.]+)").captures(&rhs) {
        return address_space_of(body, &c[1], depth + 1);
    }
    // a load from a local the pointer was stored to once (before SROA: an inlined parameter's copy)
    if let Some(c) = regex!(r"^load [^,]+, [^,]+\* (%[\w.]+)").captures(&rhs) {
        let stores: Vec<String> = Regex::new(&format!(r"(?m)^\s+store [^,]+ (%[\w.]+|null), [^,]+\* {}(?:,|$)", regex::escape(&c[1]))).unwrap().captures_iter(body).map(|s| s[1].to_string()).collect();
        if let [v] = stores.as_slice() {
            return address_space_of(body, v, depth + 1);
        }
    }
    None
}

/// The address space of the global a constant expression casts to the flat one.
fn global_space(expr: &str) -> Option<String> {
    regex!(r"addrspacecast \([^@]*? addrspace\((\d)\)\* @").captures(expr).map(|c| c[1].to_string())
}

/// `__msl_atomic_<op>_<u|s|n>_<i32|f32>` placeholders -> `air.atomic.<global|local>.<op>[.<u|s>].<i32|f32>`
/// on the pointer's address space (scope 2 device, 1 threadgroup). Observed shapes: ops (p, v, order,
/// scope, 0, false); load (p, order, scope, 0, false); cmpxchg.weak (p, expected*, desired, order,
/// order, scope, 0, false).
pub fn resolve_atomics(ir: &str) -> Result<String, String> {
    // (in the order of their first use, as Xcode declares them)
    let mut decls: Vec<(String, String, String, String)> = Vec::new();
    let mut err = None;
    let mut n = 0;
    let pat = regex!(r"(?m)^(\s*)(?:(%[\w.]+) = )?(?:tail )?call (?:(?:spir_func|noundef|fast|nnan|ninf|nsz|arcp|contract|afn|reassoc) )*(?:i32|float|void) @__msl_atomic_(\w+?)_([usn])_(i32|f32)\(((?:i32|float)\* .*)\)(?: #\d+)?(?:, ![\w.]+ !\d+)*$");
    let out = map_functions(ir, |body| {
        replace_all(body, pat, |c: &Captures| {
            let (indent, op, sg, ty) = (&c[1], &c[3], &c[4], &c[5]);
            let lt = if ty == "f32" { "float" } else { "i32" };
            // the pointer a value or a constant expression (a threadgroup variable)
            let all = split_args(&c[6]);
            let ptr = crate::abi::parts(&all[0]).2;
            let ptr = ptr.as_str();
            let args: Vec<String> = all[1..].iter().map(|x| regex!(r"^(?:i32|float)\*? (?:noundef )?(?:nonnull )?").replace(x.trim(), "").to_string()).collect();
            let space = address_space_of(body, ptr, 0);
            let (kind, scope) = match space.as_deref() {
                Some("1") => ("global", 2),
                Some("3") => ("local", 1),
                _ => {
                    err = Some(format!("atomic on a pointer of unknown address space: {ptr}"));
                    return c[0].to_string();
                }
            };
            let space = space.unwrap();
            n += 1;
            let p = format!("%__atomp{n}");
            let pre = format!("{indent}{p} = addrspacecast {lt}* {ptr} to {lt} addrspace({space})*\n");
            let res = c.get(2).map(|m| format!("{} = ", m.as_str())).unwrap_or_default();
            // (pointer, [operands], memory orders, scope, i1 true): every atomic in the reference
            // corpus has these, on every target (probes6 q18 of 2026-12-08 for the float forms)
            let fast = if lt == "float" && op != "store" && regex!(r"\bcall (?:\w+ )*?fast ").is_match(&c[0]) { "fast " } else { "" };
            let call = if op == "cmpxchg" {
                let name = format!("air.atomic.{kind}.cmpxchg.weak.{ty}");
                { let d = (name.clone(), space.clone(), op.to_string(), lt.to_string()); if !decls.contains(&d) { decls.push(d); } }
                format!("call {fast}{lt} @{name}({lt} addrspace({space})* {p}, {lt}* {}, {lt} {}, i32 {}, i32 {}, i32 {scope}, i1 true)", args[0], args[1], args[2], args[3])
            } else {
                let name = format!("air.atomic.{kind}.{op}{}.{ty}", if sg == "n" { String::new() } else { format!(".{sg}") });
                { let d = (name.clone(), space.clone(), op.to_string(), lt.to_string()); if !decls.contains(&d) { decls.push(d); } }
                if op == "load" {
                    format!("call {fast}{lt} @{name}({lt} addrspace({space})* {p}, i32 {}, i32 {scope}, i1 true)", args[0])
                } else {
                    // (a float result keeps the call's fast-math flag, as Xcode's call has it)
                    format!("call {fast}{} @{name}({lt} addrspace({space})* {p}, {lt} {}, i32 {}, i32 {scope}, i1 true)", if op == "store" { "void" } else { lt }, args[0], args[1])
                }
            };
            format!("{pre}{indent}{res}{call}")
        })
    });
    if let Some(e) = err {
        return Err(e);
    }
    let mut out = regex!(r"(?m)^declare [^\n]*@__msl_atomic_\w+\([^\n]*\n").replace_all(&out, "").to_string();
    for (name, space, op, lt) in decls {
        out += &match op.as_str() {
            "load" => format!("\ndeclare {lt} @{name}({lt} addrspace({space})*, i32, i32, i1)\n"),
            "cmpxchg" => format!("\ndeclare {lt} @{name}({lt} addrspace({space})*, {lt}*, {lt}, i32, i32, i32, i1)\n"),
            _ => format!("\ndeclare {} @{name}({lt} addrspace({space})*, {lt}, i32, i32, i1)\n", if op == "store" { "void" } else { &lt }),
        };
    }
    Ok(out)
}

/// Calls to `@"air....%AS%..."` name the address space of their first flat pointer
/// argument (simdgroup matrix load/store .p1f32 / .p3f32): trace it, cast the
/// pointer and fill the name in.
pub fn resolve_as_markers(ir: &str) -> Result<String, String> {
    let decls: Vec<(String, String)> = regex!(r#"(?m)^declare [^\n]*@"(air\.[^"]*%AS%[^"]*)"\([^\n]*$"#).captures_iter(ir).map(|c| (c[1].to_string(), c[0].to_string())).collect();
    if decls.is_empty() {
        return Ok(ir.to_string());
    }
    let mut used: BTreeSet<(String, String, usize, String)> = BTreeSet::new();
    let mut err = None;
    let mut n = 0;
    let call_re = regex!(r#"(?m)^(\s*)(%[\w.]+ = )?((?:tail )?call [^@]*)@"(air\.[^"]*%AS%[^"]*)"\((.*)\)(?: #\d+)?(?:, ![\w.]+ !\d+)*$"#);
    let mut out = map_functions(ir, |body| {
        replace_all(body, call_re, |c: &Captures| {
            let (indent, lhs, head, name) = (&c[1], c.get(2).map(|m| m.as_str()).unwrap_or(""), &c[3], &c[4]);
            let mut parts = split_args(&c[5]);
            for k in 0..parts.len() {
                // a flat pointer: a value or a constant expression (a threadgroup variable)
                let (pty, _, value) = crate::abi::parts(&parts[k]);
                let Some(ty) = pty.strip_suffix('*').filter(|t| !t.contains("addrspace")) else { continue };
                let Some(space) = address_space_of(body, &value, 0) else {
                    err = Some(format!("{name} on a pointer of unknown address space"));
                    return c[0].to_string();
                };
                n += 1;
                let ty = ty.trim().to_string();
                let cast = format!("{indent}%__asp{n} = addrspacecast {ty}* {value} to {ty} addrspace({space})*\n");
                parts[k] = format!("{ty} addrspace({space})* %__asp{n}");
                let real = name.replace("%AS%", &space);
                used.insert((name.to_string(), real.clone(), k, space));
                return format!("{cast}{indent}{lhs}{head}@\"{real}\"({})", parts.join(", "));
            }
            err = Some(format!("{name}: no pointer argument"));
            c[0].to_string()
        })
    });
    if let Some(e) = err {
        return Err(e);
    }
    for (_, d) in &decls {
        out = out.replace(&format!("{d}\n"), "");
    }
    for (name, real, k, space) in used {
        let d = &decls.iter().find(|(n, _)| *n == name).unwrap().1;
        let (head, rest) = d.split_once(&format!("@\"{name}\"(")).unwrap();
        let mut params = split_args(&rest[..rest.rfind(')').unwrap()]);
        if let Some(star) = params[k].find('*') {
            params[k] = format!("{} addrspace({space})*{}", &params[k][..star], &params[k][star + 1..]);
        }
        out += &format!("\n{head}@\"{real}\"({})\n", params.join(", "));
    }
    Ok(out)
}

/// Only `keep` (and our vector types' members) stay `alwaysinline`, for a
/// step inlining what Xcode's frontend has no call for: the entry points'
/// stage functions (Xcode's entry point is the user's function), vector
/// construction and conversion and a bool vector's members (Xcode's frontend
/// builds them in place). The others' `alwaysinline` becomes `"msl.ai"` until
/// `restore_always_inline`.
pub fn only_frontend_inlines(ir: &str, keep: &BTreeSet<String>) -> String {
    let groups: std::collections::HashMap<String, String> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let mut next = groups.keys().filter_map(|k| k.parse::<usize>().ok()).max().map_or(0, |m| m + 1);
    let mut added: std::collections::BTreeMap<String, usize> = Default::default();
    let held = |a: &str| a.split(' ').map(|w| if w == "alwaysinline" { "\"msl.ai\"" } else { w }).collect::<Vec<_>>().join(" ");
    let out = replace_all(ir, regex!(r#"(?m)^(define [^\n]*?@("?[\w.$]+"?)\([^\n]*\))([^\n]*?)(?: #(\d+))?((?: comdat(?:\([^)\n]*\))?)?(?: align \d+)?)? \{$"#), |c| {
        let name = &c[2];
        if keep.contains(name) || regex!(r"^_ZNK?5metal(?:7__vpart|7__place|8__vchain|7__widen|9__boolvec|5__vec|14__convert_each|8__unpack)").is_match(name) {
            return c[0].to_string();
        }
        let group = match c.get(4) {
            Some(g) if groups.get(g.as_str()).is_some_and(|a| a.split(' ').any(|w| w == "alwaysinline")) => {
                let n = *added.entry(g.as_str().to_string()).or_insert_with(|| {
                    next += 1;
                    next - 1
                });
                format!(" #{n}")
            }
            Some(g) => format!(" #{}", g.as_str()),
            None => String::new(),
        };
        format!("{}{}{group}{} {{", &c[1], held(&c[3]), c.get(5).map_or("", |m| m.as_str()))
    });
    let mut out = out;
    for (old, new) in &added {
        out += &format!("\nattributes #{new} = {{ {} }}", held(&groups[old]));
    }
    out + "\n"
}

/// Each stage function's entry point, its name and the label of the block before its
/// return block (None: it returns from its first block).
pub fn return_places(ir: &str, home: &std::collections::HashMap<String, String>) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    for (stage, entry) in home {
        let Some((_, body)) = crate::text::find_define(ir, stage) else { continue };
        let mut labels: Vec<String> = vec!["entry".into()];
        let mut ret_block = None;
        for l in body.lines() {
            if let Some(c) = regex!(r"^([\w.$-]+):").captures(l) {
                labels.push(c[1].to_string());
            } else if l.trim_start().starts_with("ret ") {
                ret_block = Some(labels.len() - 1);
            }
        }
        if let Some(r) = ret_block {
            out.push((entry.clone(), stage.trim_matches('"').to_string(), if r == 0 { None } else { Some(labels[r - 1].clone()) }));
        }
    }
    out.sort();
    out
}

/// The inliner moves an inlined function's return block to after all its blocks
/// (`<function>.exit`); Xcode inlines no entry point, so the return stays where the
/// user's function had it: after the block that came before it (`return_places`).
pub fn place_inlined_returns(ir: &str, returns: &[(String, String, Option<String>)]) -> String {
    let mut ir = ir.to_string();
    for (entry, stage, before) in returns {
        let Some(before) = before else { continue };
        let Some(start) = ir.find(&format!("@{entry}(")).map(|i| ir[..i].rfind('\n').map_or(0, |n| n + 1)).filter(|&l| ir[l..].starts_with("define ")) else { continue };
        let end = start + ir[start..].find("\n}\n").map(|e| e + 1).unwrap_or(ir.len() - start);
        let f = ir[start..end].to_string();
        // the blocks: (label, text)
        let mut blocks: Vec<(String, String)> = Vec::new();
        let (head, rest) = f.split_once('\n').unwrap_or((&f, ""));
        for line in rest.split_inclusive('\n') {
            match regex!(r"^([\w.$-]+):").captures(line) {
                Some(c) => blocks.push((c[1].to_string(), line.to_string())),
                None if blocks.is_empty() => blocks.push(("entry".into(), line.to_string())),
                None => blocks.last_mut().unwrap().1.push_str(line),
            }
        }
        let exit = format!("{stage}.exit");
        let after = if before == "entry" { blocks.first().map(|b| b.0.clone()) } else { Some(format!("{before}.i")) };
        let (Some(from), Some(after)) = (blocks.iter().position(|b| b.0 == exit), after) else { continue };
        let Some(to) = blocks.iter().position(|b| b.0 == after) else { continue };
        if from == to + 1 {
            continue;
        }
        let b = blocks.remove(from);
        let to = blocks.iter().position(|x| x.0 == after).unwrap();
        blocks.insert(to + 1, b);
        let body: String = blocks.into_iter().map(|b| b.1).collect();
        // the block moved ahead of others: its unnamed values numbered in order again
        ir.replace_range(start..end, &renumber_values(&format!("{head}\n{body}")));
    }
    ir
}

/// A function's unnamed values (`%7 = `, `7:`, its parameters) numbered in the order
/// they're defined, as LLVM's parser requires: the k-th takes the k-th smallest number
/// they had, so the numbers an unlabeled entry block takes are kept.
fn renumber_values(f: &str) -> String {
    let (head, body) = f.split_once('\n').unwrap_or((f, ""));
    let params = head.find('(').map(|o| &head[o..balanced(head.as_bytes(), o, b'(', b')')]).unwrap_or("");
    let mut defs: Vec<u64> = regex!(r"%(\d+)\b").captures_iter(params).filter_map(|c| c[1].parse().ok()).collect();
    defs.extend(regex!(r"(?m)^(?:\s+%(\d+) = |(\d+):)").captures_iter(body).filter_map(|c| c.get(1).or(c.get(2))?.as_str().parse::<u64>().ok()));
    let mut sorted = defs.clone();
    sorted.sort_unstable();
    if sorted == defs {
        return f.to_string();
    }
    let map: std::collections::HashMap<u64, u64> = defs.iter().copied().zip(sorted).collect();
    let renamed = |s: &str| {
        replace_all(s, regex!(r"(?m)%(\d+)\b|^(\d+):"), |c| match (c.get(1), c.get(2)) {
            (Some(n), _) => format!("%{}", n.as_str().parse().ok().and_then(|n: u64| map.get(&n)).map_or(n.as_str().to_string(), |m| m.to_string())),
            (_, Some(n)) => format!("{}:", n.as_str().parse().ok().and_then(|n: u64| map.get(&n)).map_or(n.as_str().to_string(), |m| m.to_string())),
            _ => c[0].to_string(),
        })
    };
    format!("{}\n{}", renamed(head), renamed(body))
}

/// The inliner puts an inlined function's allocas first in the entry block, before the
/// entry point's own (its parameters' spills, which Xcode's entry point doesn't have):
/// the entry point's go first, so SROA promotes the user's variables in their order.
pub fn own_allocas_first(ir: &str, entries: &[String]) -> String {
    map_functions(ir, |f| {
        let head = f.lines().next().unwrap_or("");
        let Some(name) = regex!(r#"@("?[\w.$]+"?)\("#).captures(head).map(|c| c[1].trim_matches('"').to_string()) else { return f.to_string() };
        if !entries.contains(&name) {
            return f.to_string();
        }
        let lines: Vec<&str> = f.split_inclusive('\n').collect();
        // the entry block's leading allocas
        let first = lines.iter().position(|l| regex!(r"^\s+%[\w.]+ = alloca ").is_match(l));
        let Some(first) = first else { return f.to_string() };
        let end = lines[first..].iter().position(|l| !regex!(r"^\s+%[\w.]+ = alloca ").is_match(l)).map_or(lines.len(), |n| first + n);
        let (theirs, ours): (Vec<&str>, Vec<&str>) = lines[first..end].iter().copied().partition(|l| regex!(r"^\s+%[\w.]+\.i\d* = alloca ").is_match(l));
        let mut out: String = lines[..first].concat();
        out += &ours.concat();
        out += &theirs.concat();
        out += &lines[end..].concat();
        out
    })
}

/// The lifetime markers the inliner adds for an inlined function's locals (clang's
/// own carry an attribute group): Xcode's entry point is the user's function, inlined
/// nowhere, so it has none of them, and they'd keep its return block apart.
pub fn drop_inliner_lifetimes(ir: &str) -> String {
    regex!(r"(?m)^\s+call void @llvm\.lifetime\.(?:start|end)\.p0i8\(i64 -?\d+, i8\* (?:nonnull )?%[\w.]+\)\n").replace_all(ir, "").to_string()
}

/// `alwaysinline` back where `only_frontend_inlines` held it.
pub fn restore_always_inline(ir: &str) -> String {
    ir.replace("\"msl.ai\"", "alwaysinline")
}

/// Xcode's AIR alias scopes: each entry point gets a domain
/// (air-alias-scopes(<fn>)), a scope for each pointer parameter
/// (air-alias-scope-arg(<index>)), one for all its textures and one for all its
/// samplers. A load, a store or an argmemonly call whose every pointer comes from
/// those parameters (through GEPs, casts, phis and selects) gets the scopes of
/// those it uses (!alias.scope) and of all the others (!noalias); an access
/// through anything else (a global, a local, a loaded pointer) gets none. Run
/// before O2's inliner walk (as Xcode's AIRAliasScopePropagation) and again on
/// what O2 left; the parameters have no `noalias`.
pub fn xcode_alias_scopes(ir: &str, entries: &[String]) -> String {
    alias_scopes(ir, entries, false)
}

/// `xcode_alias_scopes` again on what O2 left: a load or store O2 left without scopes
/// keeps none (Xcode's scopes come before its O2, which drops them where it merges two
/// accesses: SimplifyCFG's hoisting), and the others get theirs afresh.
pub fn xcode_alias_scopes_kept(ir: &str, entries: &[String]) -> String {
    alias_scopes(ir, entries, true)
}

fn alias_scopes(ir: &str, entries: &[String], retag_only: bool) -> String {
    let groups_of: std::collections::HashMap<String, String> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let attrs_of = |tail: &str| -> String {
        let mut a = tail.to_string();
        for g in regex!(r"#(\d+)").captures_iter(tail) {
            a += " ";
            a += groups_of.get(&g[1].to_string()).map(String::as_str).unwrap_or("");
        }
        a.split('"').next().unwrap_or("").to_string()
    };
    // each function's own attributes, by name
    let mut fn_attrs: std::collections::HashMap<String, String> = Default::default();
    for l in ir.lines().filter(|l| l.starts_with("declare ") || l.starts_with("define ")) {
        let Some(c) = regex!(r#"@("?[\w.$]+"?)\("#).captures(l) else { continue };
        let name = c[1].to_string();
        let open = c.get(0).unwrap().end() - 1;
        let close = balanced(l.as_bytes(), open, b'(', b')');
        fn_attrs.insert(name, attrs_of(&l[close..]));
    }
    let mut next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
    let mut nodes = String::new();
    // before O2 an access that gets no scope gets a placeholder (a scope no !noalias
    // names, so of no account to the alias analysis), which O2 carries through inlining,
    // SROA and CSE and drops where it drops scopes (hoisting); after O2 what has a scope
    // gets its own, and what has none keeps none, as in Xcode's
    // (numbered once the real scopes are)
    let pending = "__msl_pending__";
    // the first run's note of each entry point's directly accessed parameters (for the second)
    let direct: std::collections::HashMap<String, BTreeSet<String>> = regex!(r#"(?m)^!\d+ = !\{!"msl-scoped", !"([^"]+)"((?:, !"[^"]+")*)\}$"#)
        .captures_iter(ir)
        .map(|c| (c[1].to_string(), regex!(r#"!"([^"]+)""#).captures_iter(&c[2]).map(|x| x[1].to_string()).collect()))
        .collect();
    let mut notes: Vec<String> = Vec::new();
    // each defined function's parameters and body, to tell whether a call's pointer argument is one the
    // callee (or one it passes it to) uses: Xcode's scopes, made as its inliner walks the calls, name a
    // parameter an inlined access goes through, not one only passed along (an mxfp kernel's `biases`)
    let defined: std::collections::HashMap<String, (Vec<String>, String)> = if retag_only {
        Default::default()
    } else {
        let mut m = std::collections::HashMap::new();
        for c in regex!(r#"(?ms)^(define [^\n]*)\n(.*?)^\}"#).captures_iter(ir) {
            let head = &c[1];
            let Some(n) = regex!(r#"@("?[\w.$]+"?)\("#).captures(head) else { continue };
            let open = n.get(0).unwrap().end() - 1;
            let close = balanced(head.as_bytes(), open, b'(', b')');
            let params = split_args(&head[open + 1..close - 1]).iter().map(|p| p.rsplit_once(' ').map(|(_, v)| v.to_string()).unwrap_or_default()).collect();
            m.insert(n[1].trim_matches('"').to_string(), (params, c[2].to_string()));
        }
        m
    };
    fn param_used(f: &str, k: usize, defined: &std::collections::HashMap<String, (Vec<String>, String)>, memo: &mut std::collections::HashMap<(String, usize), bool>, depth: u32) -> bool {
        if let Some(u) = memo.get(&(f.to_string(), k)) {
            return *u;
        }
        let Some((params, body)) = defined.get(f) else { return true };
        let Some(v) = params.get(k).filter(|v| v.starts_with('%')).cloned() else { return true };
        if depth > 16 {
            return true;
        }
        memo.insert((f.to_string(), k), false);
        let lines: Vec<&str> = body.lines().collect();
        let used = value_used(&v, &lines, defined, memo, depth);
        memo.insert((f.to_string(), k), used);
        used
    }
    // whether a value has a use other than as an argument a called function here never uses
    fn value_used(v: &str, lines: &[&str], defined: &std::collections::HashMap<String, (Vec<String>, String)>, memo: &mut std::collections::HashMap<(String, usize), bool>, depth: u32) -> bool {
        let word = Regex::new(&format!(r"{}(?:[^\w.$]|$)", regex::escape(v))).unwrap();
        let def = Regex::new(&format!(r"^\s+{} = ", regex::escape(v))).unwrap();
        for l in lines.iter().filter(|l| word.is_match(l) && !def.is_match(l)) {
            let call = regex!(r#"call [^@]*@("?[\w.$]+"?)\("#).captures(l);
            let Some(c) = call.filter(|c| defined.contains_key(c[1].trim_matches('"'))) else { return true };
            let g = c[1].trim_matches('"').to_string();
            let open = c.get(0).unwrap().end() - 1;
            let close = balanced(l.as_bytes(), open, b'(', b')');
            let args = split_args(&l[open + 1..close - 1]);
            let at: Vec<usize> = args.iter().enumerate().filter(|(_, a)| a.rsplit_once(' ').is_some_and(|(_, x)| x == v)).map(|(j, _)| j).collect();
            if at.is_empty() || word.is_match(&l[..open]) || word.is_match(&l[close..]) || at.iter().any(|j| param_used(&g, *j, defined, memo, depth + 1)) {
                return true;
            }
        }
        false
    }
    let mut use_memo: std::collections::HashMap<(String, usize), bool> = Default::default();
    // (an entry point's own accesses, and its calls the inliner takes: it gives what it
    // brings in the call's scopes, when Xcode's would come; a function inlined later was
    // simplified before, as Xcode's are before their scopes)
    let access = regex!(r#"^\s+(?:(?:%[\w.]+ = )?(?:load|store) |(?:%[\w.]+ = )?(?:tail )?call [^@]*@(?:llvm\.mem(?:cpy|move|set)\.|"?[_a-zA-Z][\w.$]*"?\())"#);
    let pend = |l: &str| -> String {
        let intrinsic = regex!(r#"call [^@]*@"?(?:air\.|llvm\.(?:lifetime|experimental|dbg|assume))"#).is_match(l);
        if access.is_match(l) && !intrinsic && !l.contains("!alias.scope") { format!("{l}, !alias.scope !{pending}") } else { l.to_string() }
    };
    let ir = map_functions(ir, |f| {
        let head = f.lines().next().unwrap_or("");
        let Some(name) = regex!(r#"@("?[\w.$]+"?)\("#).captures(head).map(|c| c[1].trim_matches('"').to_string()) else { return f.to_string() };
        if !entries.contains(&name) {
            if !retag_only {
                return f.to_string();
            }
            let lines: Vec<String> = f.lines().map(|l| regex!(r", !(?:alias\.scope|noalias) !\d+").replace_all(l, "").to_string()).collect();
            return lines.join("\n") + if f.ends_with('\n') { "\n" } else { "" };
        }
        let open = head.find(&format!("{name}(")).unwrap() + name.len();
        let close = balanced(head.as_bytes(), open, b'(', b')');
        // the groups in parameter order, and each pointer parameter's group
        let mut groups: Vec<String> = Vec::new();
        let mut param_group: std::collections::HashMap<String, usize> = Default::default();
        let body = &f[head.len().min(f.len())..];
        // after O2, the parameters a load or store had a scope of in the first run (O2 may have dropped
        // a parameter's last access, as MLX's bool divide drops `b`'s load; Xcode's scopes, made before
        // its O2, still name it in every !noalias; one only passed to a call, as an mxfp kernel's
        // `biases`, has none)
        let prior: BTreeSet<String> = direct.get(&name).cloned().unwrap_or_default();
        for (k, p) in split_args(&head[open + 1..close - 1]).iter().enumerate() {
            let Some((ty, value)) = p.rsplit_once(' ') else { continue };
            if !ty.contains('*') {
                continue;
            }
            let label = if regex!(r"%struct\._(?:texture|depth)_").is_match(ty) {
                "textures".to_string()
            } else if ty.contains("%struct._sampler_t") {
                "samplers".to_string()
            } else {
                format!("arg({k})")
            };
            // a parameter the function doesn't use has no scope (its index is still its own): Xcode's
            // domains name only the buffers a kernel reads or writes (MLX's batch_0 kernels: no scopes for
            // the batch shapes and strides they never touch)
            if !prior.contains(&label) && !Regex::new(&format!(r"{}(?:[^\w.$]|$)", regex::escape(value))).unwrap().is_match(body) {
                continue;
            }
            let g = groups.iter().position(|x| *x == label).unwrap_or_else(|| {
                groups.push(label);
                groups.len() - 1
            });
            param_group.insert(value.to_string(), g);
        }
        if groups.is_empty() {
            let lines: Vec<String> = if retag_only { f.lines().map(|l| regex!(r", !(?:alias\.scope|noalias) !\d+").replace_all(l, "").to_string()).collect() } else { f.lines().map(pend).collect() };
            return lines.join("\n") + if f.ends_with('\n') { "\n" } else { "" };
        }
        let domain = next;
        next += 1;
        nodes += &format!("!{domain} = distinct !{{!{domain}, !\"air-alias-scopes({name})\"}}\n");
        let scopes: Vec<usize> = groups
            .iter()
            .map(|g| {
                let n = next;
                next += 1;
                nodes += &format!("!{n} = distinct !{{!{n}, !{domain}, !\"air-alias-scope-{g}\"}}\n");
                n
            })
            .collect();
        let mut lists: std::collections::HashMap<Vec<usize>, usize> = Default::default();
        let mut list = |ids: Vec<usize>, nodes: &mut String, next: &mut usize| -> usize {
            *lists.entry(ids.clone()).or_insert_with(|| {
                let n = *next;
                *next += 1;
                *nodes += &format!("!{n} = !{{{}}}\n", ids.iter().map(|i| format!("!{}", scopes[*i])).collect::<Vec<_>>().join(", "));
                n
            })
        };
        let defs: std::collections::HashMap<String, String> = f.lines().filter_map(|l| regex!(r"^\s+(%[\w.]+) = (.*)$").captures(l).map(|c| (c[1].to_string(), c[2].to_string()))).collect();
        // the parameters' groups a pointer comes from, or None (anything else)
        thread_local! {
            static PATH: std::cell::RefCell<BTreeSet<String>> = const { std::cell::RefCell::new(BTreeSet::new()) };
        }
        fn trace(v: &str, defs: &std::collections::HashMap<String, String>, param_group: &std::collections::HashMap<String, usize>, out: &mut BTreeSet<usize>, depth: u32) -> bool {
            if depth > 64 {
                return false;
            }
            if let Some(g) = param_group.get(v) {
                out.insert(*g);
                return true;
            }
            let Some(d) = defs.get(v) else { return false };
            if let Some(c) = regex!(r"^getelementptr (?:inbounds )?[^,]+, [^,]*?\*\s+(%[\w.]+)").captures(d) {
                return trace(&c[1], defs, param_group, out, depth + 1);
            }
            if let Some(c) = regex!(r"^(?:bitcast|addrspacecast) .*?\*\s+(%[\w.]+) to ").captures(d) {
                return trace(&c[1], defs, param_group, out, depth + 1);
            }
            if d.starts_with("phi ") {
                // a loop's pointer (`x += n`: the phi's latch value derived from the phi itself)
                // comes from where its other values do: a phi already on the way adds nothing
                if PATH.with(|p| p.borrow().contains(v)) {
                    return true;
                }
                let incoming: Vec<String> = regex!(r"\[ ([^,\]]+), %[\w.]+ \]").captures_iter(d).map(|c| c[1].trim().to_string()).collect();
                PATH.with(|p| p.borrow_mut().insert(v.to_string()));
                let all = !incoming.is_empty() && incoming.iter().all(|x| trace(x, defs, param_group, out, depth + 1));
                PATH.with(|p| p.borrow_mut().remove(v));
                return all;
            }
            if d.starts_with("select ") {
                let ops = split_args(d.strip_prefix("select ").unwrap_or(""));
                return ops.len() == 3 && ops[1..].iter().all(|o| o.rsplit_once(' ').is_some_and(|(_, x)| trace(x, defs, param_group, out, depth + 1)));
            }
            false
        }
        let pointer_operand = |p: &str| -> Option<String> { p.rsplit_once(' ').filter(|(t, _)| t.contains('*')).map(|(_, v)| v.to_string()) };
        let lines: Vec<String> = f
            .lines()
            .map(|l| {
                // Xcode's parameters have no noalias
                if l.starts_with("define ") {
                    let open = l.find(&format!("{name}(")).unwrap() + name.len();
                    let close = balanced(l.as_bytes(), open, b'(', b')');
                    return format!("{}{}{}", &l[..open], l[open..close].replace(" noalias", ""), &l[close..]);
                }
                let scoped = regex!(r", !(?:alias\.scope|noalias) !\d+");
                // (calls our lowering made after O2 never had scopes to lose)
                if retag_only && !scoped.is_match(l) && regex!(r"^\s+(?:%[\w.]+ = )?(?:load|store) ").is_match(l) {
                    return l.to_string();
                }
                let unscoped = scoped.replace_all(l, "").to_string();
                let l = unscoped.as_str();
                let t = l.trim();
                let mut ptrs: Vec<String> = Vec::new();
                if let Some(c) = regex!(r"^(?:%[\w.]+ = )?load (?:volatile )?(.*)$").captures(t) {
                    let args = split_args(c[1].split(", align").next().unwrap_or(""));
                    if args.len() >= 2 {
                        ptrs.push(args[1].clone());
                    }
                } else if let Some(c) = regex!(r"^store (?:volatile )?(.*)$").captures(t) {
                    let args = split_args(c[1].split(", align").next().unwrap_or(""));
                    if args.len() >= 2 {
                        ptrs.push(args[1].clone());
                    }
                } else if let Some(c) = regex!(r#"^(?:%[\w.]+ = )?(?:tail )?call [^@]*@("?[\w.$]+"?)\("#).captures(t) {
                    let open = c.get(0).unwrap().end() - 1;
                    let close = balanced(t.as_bytes(), open, b'(', b')');
                    let attrs = format!("{} {}", fn_attrs.get(&c[1].to_string()).map(String::as_str).unwrap_or(""), attrs_of(t[close..].split(", !").next().unwrap_or("")));
                    if attrs.split(' ').any(|a| a == "readnone") || !attrs.split(' ').any(|a| a == "argmemonly") {
                        return l.to_string();
                    }
                    ptrs = split_args(&t[open + 1..close - 1]).into_iter().filter(|p| p.rsplit_once(' ').is_some_and(|(ty, _)| ty.contains('*'))).collect();
                } else {
                    return l.to_string();
                }
                if ptrs.is_empty() {
                    return l.to_string();
                }
                let mut used = BTreeSet::new();
                for p in &ptrs {
                    let Some(v) = pointer_operand(p) else { return l.to_string() };
                    if p.contains('@') || !trace(&v, &defs, &param_group, &mut used, 0) {
                        return l.to_string();
                    }
                }
                let scope: Vec<usize> = (0..groups.len()).filter(|g| used.contains(g)).collect();
                let noalias: Vec<usize> = (0..groups.len()).filter(|g| !used.contains(g)).collect();
                let mut out = l.to_string();
                out += &format!(", !alias.scope !{}", list(scope, &mut nodes, &mut next));
                if !noalias.is_empty() {
                    out += &format!(", !noalias !{}", list(noalias, &mut nodes, &mut next));
                }
                out
            })
            .collect();
        if !retag_only {
            // which parameters' scopes an access has, or a call's argument its callee uses (noted for the
            // second run)
            let by_id: std::collections::HashMap<usize, Vec<usize>> = lists.iter().map(|(ids, n)| (*n, ids.clone())).collect();
            let mut seen: BTreeSet<usize> = BTreeSet::new();
            for l in &lines {
                let call = regex!(r#"call [^@]*@("?[\w.$]+"?)\("#).captures(l).filter(|c| defined.contains_key(c[1].trim_matches('"')));
                if let Some(c) = call {
                    // a call to a function here: the pointer arguments it (or what it calls) uses
                    let g = c[1].trim_matches('"').to_string();
                    let open = c.get(0).unwrap().end() - 1;
                    let close = balanced(l.as_bytes(), open, b'(', b')');
                    for (j, a) in split_args(&l[open + 1..close - 1]).iter().enumerate() {
                        let Some(v) = pointer_operand(a) else { continue };
                        if param_used(&g, j, &defined, &mut use_memo, 0) {
                            let mut out = BTreeSet::new();
                            if trace(&v, &defs, &param_group, &mut out, 0) {
                                seen.extend(out);
                            }
                        }
                    }
                } else if let Some(c) = regex!(r"^\s+.*, !alias\.scope !(\d+)").captures(l) {
                    // (a load whose value nothing uses, once inlined, is gone before Xcode's scopes: MLX's
                    // reduce kernels pass `reduce_ndim` to a constructor that ignores it)
                    if let Some(v) = regex!(r"^\s+(%[\w.]+) = load ").captures(l) {
                        let all: Vec<&str> = lines.iter().map(String::as_str).collect();
                        if !value_used(&v[1], &all, &defined, &mut use_memo, 0) {
                            continue;
                        }
                    }
                    seen.extend(by_id.get(&c[1].parse::<usize>().unwrap()).into_iter().flatten().copied());
                }
            }
            notes.push(format!("!{{!\"msl-scoped\", !\"{name}\"{}}}", seen.iter().map(|g| format!(", !\"{}\"", groups[*g])).collect::<String>()));
        }
        let lines: Vec<String> = if retag_only { lines } else { lines.iter().map(|l| pend(l)).collect() };
        lines.join("\n") + if f.ends_with('\n') { "\n" } else { "" }
    });
    let mut ir = ir;
    if retag_only {
        // the first run's notes go
        ir = regex!(r"(?m)^!msl\.scoped = .*\n").replace(&ir, "").to_string();
        ir = regex!(r#"(?m)^!\d+ = !\{!"msl-scoped", .*\n"#).replace_all(&ir, "").to_string();
    }
    if ir.contains(pending) {
        nodes += &format!("!{} = distinct !{{!{}, !\"msl-pending\"}}\n!{} = distinct !{{!{}, !{}, !\"msl-pending\"}}\n!{} = !{{!{}}}\n", next, next, next + 1, next + 1, next, next + 2, next + 1);
        ir = ir.replace(pending, &(next + 2).to_string());
        next += 3;
    }
    if !retag_only && !notes.is_empty() {
        let ids: Vec<usize> = (0..notes.len()).map(|i| next + i).collect();
        for (i, n) in ids.iter().zip(&notes) {
            nodes += &format!("!{i} = {n}\n");
        }
        nodes += &format!("!msl.scoped = !{{{}}}\n", ids.iter().map(|i| format!("!{i}")).collect::<Vec<_>>().join(", "));
    }
    ir.trim_end().to_string() + "\n" + &nodes
}

/// Whether Xcode's alias analysis takes address space 2 as constant memory: only while
/// nothing in the module writes it. A function constant a kernel reads has a program-scope
/// copy there that the static initializer stores to; with one, a barrier or a call writing
/// through a pointer is a write to constant buffers too, as to any memory (an unused one is
/// gone before: probes/p57_constmem_none, _unused, _used).
pub fn constant_memory_immutable(ir: &str) -> bool {
    !regex!(r"(?m)^\s+store [^\n]*addrspace\(2\)\*").is_match(ir)
}

/// Xcode's alias analysis knows address space 2 is constant (`constant_memory_immutable`), so
/// its loads are as invariant to its optimiser as `!invariant.load` makes them to ours. For
/// O2 only (`strip_invariant_loads` after).
pub fn constant_loads_invariant(ir: &str) -> String {
    let next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
    let out = regex!(r"(?m)^(\s+%[\w.]+ = load [^,]+, [^,]* addrspace\(2\)\* [^,]+, align \d+)(.*)$").replace_all(ir, |c: &Captures| format!("{}, !invariant.load !{next}{}", &c[1], &c[2]));
    format!("{}\n!{next} = !{{}}\n", out.trim_end())
}

/// Each entry point where its layers are (the first of them defined): Xcode's front end
/// emits the entry point where the user wrote it, so what its body first refers to (the
/// lifetime markers, say) is declared after it, where ours, a wrapper after the file,
/// came after its stage function's.
pub fn entries_at_stages(ir: &str, home: &std::collections::HashMap<String, String>) -> String {
    // The text as gaps and functions (each with the attributes comment above it, if any), split
    // once; each entry's move is made on that list, as the text edit it stands for would be
    // (re-splitting the whole module for each entry was quadratic: MLX's have thousands).
    enum Part {
        Gap(String),
        Fn(usize),
    }
    let fns = crate::text::functions(ir);
    let with_comment = |s: usize| -> usize {
        let prev = ir[..s.saturating_sub(1)].rfind('\n').map_or(0, |i| i + 1);
        if s > 0 && ir[prev..s].starts_with("; Function Attrs:") { prev } else { s }
    };
    let mut texts: Vec<&str> = Vec::new();
    let mut names: Vec<Option<String>> = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    let mut pos = 0;
    for &(s, e) in &fns {
        let s = with_comment(s).max(pos);
        parts.push(Part::Gap(ir[pos..s].to_string()));
        names.push(regex!(r#"^(?:; Function Attrs:[^\n]*\n)?define [^@\n]*@("?[\w.$]+"?)\("#).captures(&ir[s..e]).map(|c| c[1].to_string()));
        parts.push(Part::Fn(texts.len()));
        texts.push(&ir[s..e]);
        pos = e;
    }
    parts.push(Part::Gap(ir[pos..].to_string()));
    let entries: std::collections::BTreeSet<&String> = home.values().collect();
    for e in entries {
        let at = |parts: &[Part], want: &dyn Fn(&str) -> bool| parts.iter().position(|p| matches!(p, Part::Fn(i) if names[*i].as_deref().is_some_and(|n| want(n))));
        let Some(ei) = at(&parts, &|n| n == e.as_str()) else { continue };
        let Some(ai) = at(&parts, &|n| home.get(n) == Some(e)) else { continue };
        if ai > ei {
            continue;
        }
        // the entry goes, and the newlines after it; then it goes before the first function it's home to
        let moved = parts.remove(ei);
        // (the newlines run on through gaps left empty by earlier moves)
        let mut k = ei;
        while let Some(Part::Gap(g)) = parts.get_mut(k) {
            *g = g.trim_start_matches('\n').to_string();
            if !g.is_empty() {
                break;
            }
            k += 1;
        }
        parts.insert(ai, Part::Gap("\n\n".to_string()));
        parts.insert(ai, moved);
    }
    let mut out = String::with_capacity(ir.len() + 2 * entries_len(home));
    for p in &parts {
        match p {
            Part::Gap(g) => out.push_str(g),
            Part::Fn(i) => out.push_str(texts[*i]),
        }
    }
    out
}

fn entries_len(home: &std::collections::HashMap<String, String>) -> usize {
    home.values().collect::<std::collections::BTreeSet<_>>().len()
}

#[cfg(test)]
fn entries_at_stages_by_text(ir: &str, home: &std::collections::HashMap<String, String>) -> String {

    let mut ir = ir.to_string();
    let entries: std::collections::BTreeSet<&String> = home.values().collect();
    for e in entries {
        let fns = crate::text::functions(&ir);
        let name_of = |(s, _): &(usize, usize)| regex!(r#"^define [^@\n]*@("?[\w.$]+"?)\("#).captures(&ir[*s..]).map(|c| c[1].to_string());
        let Some(&(es, ee)) = fns.iter().find(|f| name_of(f).as_deref() == Some(e.as_str())) else { continue };
        let Some(&(as_, _)) = fns.iter().find(|f| name_of(f).is_some_and(|n| home.get(&n) == Some(e))) else { continue };
        if as_ > es {
            continue;
        }
        // with the attributes comment above each, if any
        let with_comment = |s: usize| -> usize {
            let prev = ir[..s.saturating_sub(1)].rfind('\n').map_or(0, |i| i + 1);
            if s > 0 && ir[prev..s].starts_with("; Function Attrs:") { prev } else { s }
        };
        let (es, as_) = (with_comment(es), with_comment(as_));
        let block = format!("{}\n\n", &ir[es..ee]);
        let mut rest = String::with_capacity(ir.len());
        rest.push_str(&ir[..es]);
        rest.push_str(ir[ee..].trim_start_matches('\n'));
        rest.insert_str(as_, &block);
        ir = rest;
    }
    ir
}

/// A comparison of vectors is MSL's bool vector: true converts to 1. clang's vectors give
/// a mask of -1 (its `sext` of the comparison), so `float4(a < b)` gave -1.0 for true; the
/// comparison's lanes are zero-extended instead (as Xcode's convert them, unsigned).
pub fn vector_compares_as_bools(ir: &str) -> String {
    crate::text::map_functions(ir, |f| {
        let compares: BTreeSet<&str> = regex!(r"(?m)^\s+(%[\w.]+) = [if]cmp [^\n]*<\d+ x ").captures_iter(f).map(|c| c.get(1).unwrap().as_str()).collect();
        if compares.is_empty() {
            return f.to_string();
        }
        regex!(r"(?m)^(\s+%[\w.]+ = )sext (<\d+ x i1> (%[\w.]+) to <\d+ x i\d+>)").replace_all(f, |c: &Captures| {
            if compares.contains(&c[3]) { format!("{}zext {}", &c[1], &c[2]) } else { c[0].to_string() }
        })
        .to_string()
    })
}

/// A memmove between two address spaces (device and threadgroup, say) as a memcpy:
/// they're disjoint, so the copies can't overlap. Xcode's alias analysis knows that, and
/// MemCpyOpt there forwards a copy through a temporary as a memcpy; LLVM 15 has nothing
/// that knows it for spir64, so its MemCpyOpt makes a memmove (probes8 q27e).
pub fn disjoint_memmoves(ir: &str) -> String {
    let pair = regex!(r"@llvm\.memmove\.p([1-3])i8\.p([1-3])i8\.i(32|64)");
    let spaces: BTreeSet<(String, String, String)> = pair.captures_iter(ir).filter(|c| c[1] != c[2]).map(|c| (c[1].to_string(), c[2].to_string(), c[3].to_string())).collect();
    if spaces.is_empty() {
        return ir.to_string();
    }
    let mut out = ir.to_string();
    for (d, s, w) in spaces {
        let (from, to) = (format!("@llvm.memmove.p{d}i8.p{s}i8.i{w}"), format!("@llvm.memcpy.p{d}i8.p{s}i8.i{w}"));
        let declared = out.contains(&format!("declare void {to}("));
        let decl = Regex::new(&format!(r"(?m)^declare void {}\(i8 addrspace\({d}\)\* nocapture writeonly, i8 addrspace\({s}\)\* nocapture readonly, (.*)$\n", regex::escape(&from))).unwrap();
        out = if declared {
            decl.replace(&out, "").to_string()
        } else {
            decl.replace(&out, format!("declare void {to}(i8 addrspace({d})* noalias nocapture writeonly, i8 addrspace({s})* noalias nocapture readonly, $1\n").as_str()).to_string()
        };
        out = out.replace(&format!("{from}("), &format!("{to}("));
    }
    out
}

/// A method's `this` as Xcode's front end has it: `noundef` alone, on the definition and on
/// the calls (binary.metal's LogAddExp and Power, which O2 leaves uninlined; the calls'
/// `nonnull` is the optimiser's, from the object's alloca). Clang 15's ConstructAttributeList
/// gives an instance method's `this` nonnull, align and dereferenceable too.
pub fn this_attrs(ir: &str) -> String {
    let attr = regex!(r" (?:nonnull|align \d+|dereferenceable(?:_or_null)?\(\d+\))");
    let def = regex!(r#"(?m)^(define [^@\n]*@("?[\w.$]+"?)\()((?:[^,()]|\(\d+\))*? %this)([,)])"#);
    let methods: BTreeSet<String> = def.captures_iter(ir).filter(|c| attr.is_match(&c[3])).map(|c| c[2].to_string()).collect();
    if methods.is_empty() {
        return ir.to_string();
    }
    let ir = def.replace_all(ir, |c: &Captures| format!("{}{}{}", &c[1], attr.replace_all(&c[3], ""), &c[4]));
    regex!(r#"(?m)^(\s+(?:%[\w.]+ = )?(?:tail )?call [^@\n]*@("?[\w.$]+"?)\()((?:[^,()]|\(\d+\))*)"#)
        .replace_all(&ir, |c: &Captures| if methods.contains(&c[2]) { format!("{}{}", &c[1], attr.replace_all(&c[3], "")) } else { c[0].to_string() })
        .to_string()
}

/// A threadgroup variable declared in a function that isn't a stage's (an entry point's body,
/// `stages`) is an error, as
/// Xcode has it (probes8 q27f: "variables in the threadgroup address space cannot be declared
/// in a non-qualified function"). Each variable is `@_ZZ<function's encoding>E<length><name>`.
pub fn threadgroup_outside_stages(ir: &str, stages: &[String]) -> Result<(), String> {
    let stages: BTreeSet<&str> = stages.iter().map(String::as_str).collect();
    // (one in a template function is linkonce_odr, which threadgroup_statics leaves with its section mark)
    for c in regex!(r#"(?m)^@_ZZ([\w$]+) = [^\n]*?(?:addrspace\(3\) global|section "msl\.threadgroup")"#).captures_iter(ir) {
        let all = &c[1];
        // the split whose length prefix is the rest's length (a discriminator `_<n>` aside)
        let Some((enc, name)) = all.match_indices('E').rev().find_map(|(i, _)| {
            let rest = &all[i + 1..];
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let len: usize = rest[..digits].parse().ok()?;
            let ident = regex!(r"_\d*_?$").replace(&rest[digits..], "");
            (ident.len() == len || rest.len() - digits == len).then(|| (&all[..i], rest[digits..digits + len.min(rest.len() - digits)].to_string()))
        }) else {
            continue;
        };
        let function = format!("_Z{enc}");
        if !stages.contains(function.as_str()) && ir.contains(&format!("@{function}(")) {
            return Err(format!("variables in the threadgroup address space cannot be declared in a non-qualified function: `{name}` in {function}"));
        }
    }
    Ok(())
}

/// A shift's amount taken modulo its operand's width (`and` with width - 1), as Xcode's
/// front end has every `<<` and `>>` (binary.metal's shift kernels: `and i32 %b, 31`
/// on the promoted int, `and i64 %b, 63`): clang does it for OpenCL only (OpenCL 6.3j,
/// its ConstrainShiftValue). Clang names the shifts it emits for the operators `%shl` and
/// `%shr` (a bit-field's are `bf.*`); a constant amount is masked in place.
pub fn shift_masks(ir: &str) -> String {
    let mut out = String::with_capacity(ir.len() + ir.len() / 64);
    for line in ir.split_inclusive('\n') {
        let Some(c) = regex!(r"^(\s+)(%sh[lr]\d*) = (shl|ashr|lshr)((?: nuw| nsw| exact)*) (i\d+|<(\d+) x (i\d+)>) (%[\w.]+|-?\d+), (%[\w.]+|-?\d+|<[^>]*>|zeroinitializer)(.*)$").captures(line.trim_end_matches('\n')) else {
            out += line;
            continue;
        };
        let (ind, name, op, flags, ty, lhs, rhs, rest) = (&c[1], &c[2], &c[3], &c[4], &c[5], &c[8], &c[9], &c[10]);
        let elem = c.get(7).map(|m| m.as_str()).unwrap_or(ty);
        let width: u64 = elem[1..].parse().unwrap_or(0);
        if !width.is_power_of_two() {
            out += line;
            continue;
        }
        let mask = width - 1;
        let masked = if rhs.starts_with('%') {
            let m = c.get(6).map(|n| format!("<{}>", vec![format!("{elem} {mask}"); n.as_str().parse().unwrap_or(0)].join(", "))).unwrap_or(mask.to_string());
            out += &format!("{ind}{name}.mask = and {ty} {rhs}, {m}\n");
            format!("{name}.mask")
        } else if rhs == "zeroinitializer" {
            rhs.to_string()
        } else if let Some(lanes) = rhs.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
            let lanes: Option<Vec<String>> = crate::text::split_args(lanes).iter().map(|l| l.strip_prefix(&format!("{elem} ")).and_then(|v| v.parse::<i64>().ok()).map(|v| format!("{elem} {}", v as u64 & mask))).collect();
            match lanes {
                Some(l) => format!("<{}>", l.join(", ")),
                None => {
                    out += line;
                    continue;
                }
            }
        } else {
            (rhs.parse::<i64>().unwrap() as u64 & mask).to_string()
        };
        out += &format!("{ind}{name} = {op}{flags} {ty} {lhs}, {masked}{rest}\n");
    }
    out
}

/// Xcode's front end initialises a local aggregate from constants in place, where clang
/// 15 copies it from a private constant (`@__const.f.v`): element by element (vectors
/// whole, zeros too) or, when at most a quarter of more than 16 bytes isn't zero, a
/// memset and the non-zero scalars. Done here for arrays of scalars or vectors and for
/// a struct holding one (a matrix); any other aggregate of at most 64 bytes is stored
/// field by field (`split_constant_stores`); larger copies stay.
pub fn constant_inits(ir: &str) -> String {
    let types: std::collections::HashMap<&str, &str> = regex!(r"(?m)^(%[\w.]+|%\x22[^\x22]+\x22) = type \{ (.*) \}$").captures_iter(ir).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
    let consts: std::collections::HashMap<String, String> = regex!(r#"(?m)^@(__const\.[\w.$"]+) = private unnamed_addr constant (.*), align \d+$"#).captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    if consts.is_empty() {
        return ir.to_string();
    }
    let mut n = 0;
    crate::text::map_functions(ir, |f| {
        let casts: std::collections::HashMap<&str, (&str, &str)> = regex!(r"(?m)^\s+(%[\w.]+) = bitcast (.+?)\* (%[\w.]+) to i8\*$").captures_iter(f).map(|c| (c.get(1).unwrap().as_str(), (c.get(2).unwrap().as_str(), c.get(3).unwrap().as_str()))).collect();
        regex!(r"(?m)^(\s+)call void @llvm\.memcpy\.p0i8\.p0i8\.i64\(i8\* align (\d+) (%[\w.]+), i8\* align \d+ bitcast \((.+?)\* @(__const\.[\w.$]+) to i8\*\), i64 (\d+), i1 false\)$").replace_all(f, |c: &Captures| {
            let keep = c[0].to_string();
            let (ind, align, dest, ty, name, size) = (&c[1], c[2].parse::<u64>().unwrap(), &c[3], &c[4], &c[5], c[6].parse::<u64>().unwrap());
            let (Some(init), Some((cty, var))) = (consts.get(name), casts.get(dest)) else { return keep };
            if *cty != ty {
                return keep;
            }
            n += 1;
            constant_init_stores(ind, align, dest, ty, var, size, init, n)
                .or_else(|| {
                    let (_, value) = typed(init)?;
                    let mut out = String::new();
                    (size <= 64).then_some(())?;
                    split_constant_stores(&mut out, &types, ind, &format!("%__ci{n}"), var, ty, value, align)?;
                    Some(out.trim_end_matches('\n').to_string())
                })
                .unwrap_or(keep)
        })
        .to_string()
    })
}

/// (byte size, alignment) of a scalar or vector type, as AIR lays them out.
fn scalar_layout(t: &str) -> Option<(u64, u64)> {
    let s = |e: &str| match e {
        "i1" | "i8" => Some(1),
        "half" | "bfloat" | "i16" => Some(2),
        "float" | "i32" => Some(4),
        "double" | "i64" => Some(8),
        _ => None,
    };
    if let Some(c) = regex!(r"^<(\d+) x (\w+)>$").captures(t) {
        let bytes = c[1].parse::<u64>().ok()? * s(&c[2])?;
        let size = bytes.next_power_of_two();
        return Some((size, size));
    }
    s(t).map(|b| (b, b))
}

/// The stores for `constant_inits`: None when the initialiser isn't one of its shapes.
#[allow(clippy::too_many_arguments)]
fn constant_init_stores(ind: &str, align: u64, dest: &str, ty: &str, var: &str, size: u64, init: &str, n: usize) -> Option<String> {
    // the array: the struct's one field, or the object itself
    let (array_ty, array_val, field) = match regex!(r"^(\[\d+ x [^\]]+\]) (.*)$").captures(init) {
        Some(c) if init.starts_with('[') => (c[1].to_string(), c[2].to_string(), false),
        _ => {
            let c = regex!(r"^\S+ \{ (\[\d+ x [^\]]+\]) (.*) \}$").captures(init)?;
            (c[1].to_string(), c[2].to_string(), true)
        }
    };
    let a = regex!(r"^\[(\d+) x (.+)\]$").captures(&array_ty)?;
    let (count, elem) = (a[1].parse::<usize>().ok()?, a[2].to_string());
    let (esize, ealign) = scalar_layout(&elem)?;
    let lane_ty = regex!(r"^<\d+ x (\w+)>$").captures(&elem).map(|c| c[1].to_string());
    let (lane_size, _) = scalar_layout(lane_ty.as_deref().unwrap_or(&elem))?;
    // each element's value, and its lanes' values
    let values: Vec<String> = if array_val == "zeroinitializer" {
        vec!["zeroinitializer".into(); count]
    } else {
        let inner = array_val.strip_prefix('[')?.strip_suffix(']')?;
        crate::text::split_args(inner).into_iter().map(|v| v.strip_prefix(&format!("{elem} ")).map(str::to_string)).collect::<Option<Vec<_>>>()?
    };
    if values.len() != count {
        return None;
    }
    let lanes = |v: &str| -> Option<Vec<String>> {
        match &lane_ty {
            None => Some(vec![v.to_string()]),
            Some(l) => {
                let k: usize = regex!(r"^<(\d+) x").captures(&elem)?[1].parse().ok()?;
                if v == "zeroinitializer" || v == "undef" || v == "poison" {
                    return Some(vec![v.to_string(); k]);
                }
                crate::text::split_args(v.strip_prefix('<')?.strip_suffix('>')?).into_iter().map(|x| x.strip_prefix(&format!("{l} ")).map(str::to_string)).collect()
            }
        }
    };
    let zero = |x: &str| matches!(x, "zeroinitializer" | "0" | "false" | "0.000000e+00" | "0xH0000" | "undef" | "poison");
    let mut all: Vec<Vec<String>> = Vec::new();
    for v in &values {
        all.push(lanes(v)?);
    }
    let nonzero: u64 = all.iter().flatten().filter(|x| !zero(x)).count() as u64 * lane_size;
    let p = format!("%__ci{n}");
    let mut out = String::new();
    let base = if field {
        out += &format!("{ind}{p}.f = getelementptr inbounds {ty}, {ty}* {var}, i32 0, i32 0\n");
        format!("{p}.f")
    } else {
        var.to_string()
    };
    if size > 16 && nonzero * 4 <= size {
        out += &format!("{ind}call void @llvm.memset.p0i8.i64(i8* align {align} {dest}, i8 0, i64 {size}, i1 false)\n");
        for (i, ls) in all.iter().enumerate() {
            for (j, x) in ls.iter().enumerate() {
                if zero(x) {
                    continue;
                }
                let off = i as u64 * esize + j as u64 * lane_size;
                let a = if off == 0 { align } else { align.min(1 << off.trailing_zeros()) };
                let scalar = lane_ty.clone().unwrap_or(elem.clone());
                out += &format!("{ind}{p}.e{i} = getelementptr inbounds {array_ty}, {array_ty}* {base}, i32 0, i32 {i}\n");
                let target = if lane_ty.is_some() {
                    out += &format!("{ind}{p}.e{i}.{j} = getelementptr inbounds {elem}, {elem}* {p}.e{i}, i32 0, i32 {j}\n");
                    format!("{p}.e{i}.{j}")
                } else {
                    format!("{p}.e{i}")
                };
                out += &format!("{ind}store {scalar} {x}, {scalar}* {target}, align {a}\n");
            }
        }
    } else {
        out += &format!("{ind}{p}.b = bitcast {array_ty}* {base} to {elem}*\n");
        for (i, v) in values.iter().enumerate() {
            out += &format!("{ind}{p}.e{i} = getelementptr {elem}, {elem}* {p}.b, i64 {i}\n{ind}store {elem} {v}, {elem}* {p}.e{i}, align {ealign}\n");
        }
    }
    Some(out.trim_end_matches('\n').to_string())
}

/// A typed constant (`T v`) as its type and value; None for a pointer.
fn typed(s: &str) -> Option<(&str, &str)> {
    let s = s.trim();
    let end = match s.chars().next()? {
        open @ ('<' | '[' | '{') => {
            let close = match open { '<' => '>', '[' => ']', _ => '}' };
            let mut depth = 0;
            let mut end = None;
            for (i, ch) in s.char_indices() {
                if ch == open {
                    depth += 1;
                } else if ch == close {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
            }
            end?
        }
        '%' if s[1..].starts_with('"') => s[2..].find('"')? + 3,
        _ => s.find(' ')?,
    };
    let (ty, rest) = s.split_at(end);
    let value = rest.strip_prefix(' ')?;
    if value.starts_with('*') || value.starts_with("addrspace") || ty.ends_with('*') {
        return None;
    }
    Some((ty, value))
}

/// (byte size, alignment) of a type as AIR lays it out: scalars, vectors, arrays and
/// (unpacked) structs.
fn type_layout(types: &std::collections::HashMap<&str, &str>, t: &str) -> Option<(u64, u64)> {
    if let Some(l) = scalar_layout(t) {
        return Some(l);
    }
    if let Some(c) = regex!(r"^\[(\d+) x (.+)\]$").captures(t) {
        let (size, align) = type_layout(types, &c[2])?;
        return Some((c[1].parse::<u64>().ok()? * size, align));
    }
    let fields = crate::text::split_args(types.get(t)?);
    let (mut size, mut align) = (0u64, 1u64);
    for f in &fields {
        let (s, a) = type_layout(types, f)?;
        size = size.div_ceil(a) * a + s;
        align = align.max(a);
    }
    Some((size.div_ceil(align) * align, align))
}

/// Stores initialising `ptr` (a `ty`, aligned to `align`) with the constant `value`: what
/// clang's emitStoresForConstant makes of an aggregate of at most 64 bytes when the address
/// keeps its type (clang 15 passes it as an i8*, so copies from a constant instead): a
/// store per scalar or vector, through a GEP per struct field or array element. None for
/// a shape it doesn't know.
#[allow(clippy::too_many_arguments)]
fn split_constant_stores(out: &mut String, types: &std::collections::HashMap<&str, &str>, ind: &str, p: &str, ptr: &str, ty: &str, value: &str, align: u64) -> Option<()> {
    let whole = matches!(value, "zeroinitializer" | "undef" | "poison");
    // the elements' types and values, and the GEP's indices
    let (elems, struct_ty): (Vec<(String, String)>, bool) = if let Some(c) = regex!(r"^\[(\d+) x (.+)\]$").captures(ty) {
        let (count, elem) = (c[1].parse::<usize>().ok()?, c[2].to_string());
        let values: Vec<String> = if whole {
            vec![value.to_string(); count]
        } else {
            let inner = value.strip_prefix('[')?.strip_suffix(']')?;
            crate::text::split_args(inner).iter().map(|v| v.strip_prefix(&format!("{elem} ")).map(str::to_string)).collect::<Option<_>>()?
        };
        (values.into_iter().map(|v| (elem.clone(), v)).collect(), false)
    } else if let Some(fields) = types.get(ty) {
        let fields = crate::text::split_args(fields);
        let values: Vec<(String, String)> = if whole {
            fields.iter().map(|f| (f.clone(), value.to_string())).collect()
        } else {
            let inner = value.strip_prefix("{ ")?.strip_suffix(" }")?;
            crate::text::split_args(inner).iter().map(|v| typed(v).map(|(t, x)| (t.to_string(), x.to_string()))).collect::<Option<_>>()?
        };
        if values.len() != fields.len() || values.iter().zip(&fields).any(|((t, _), f)| t != f) {
            return None;
        }
        (values, true)
    } else {
        // a scalar or vector: one store
        scalar_layout(ty)?;
        *out += &format!("{ind}store {ty} {value}, {ty}* {ptr}, align {align}\n");
        return Some(());
    };
    let mut offset = 0u64;
    for (i, (t, v)) in elems.iter().enumerate() {
        let (size, a) = type_layout(types, t)?;
        offset = offset.div_ceil(a) * a;
        let at = if offset == 0 { align } else { align.min(1 << offset.trailing_zeros()) };
        let e = format!("{p}.{i}");
        let index = if struct_ty { format!("i32 0, i32 {i}") } else { format!("i64 0, i64 {i}") };
        *out += &format!("{ind}{e} = getelementptr inbounds {ty}, {ty}* {ptr}, {index}\n");
        split_constant_stores(out, types, ind, &e, &e, t, v, at)?;
        offset += size;
    }
    Some(())
}

/// Local arrays of pointers into an address space (`device const half *pm[NQ];`): codegen's
/// hold flat pointers, Xcode's pointers in their space (`alloca [2 x half addrspace(1)*]`).
/// The alloca takes the space and its element addresses follow it; each pointer stored is
/// cast into the space, each loaded cast back to flat (inferring address spaces carries on
/// from there). An array used any other way (passed to a call, say) stays as it is.
pub fn local_pointer_arrays(ir: &str, spaces: &std::collections::HashMap<String, Option<u32>>) -> String {
    if !spaces.values().any(Option::is_some) {
        return ir.to_string();
    }
    map_functions(ir, |f| {
        let mut f = f.to_string();
        let allocas: Vec<(String, String)> = regex!(r"(?m)^\s+%([\w.]+) = alloca (\[.*\]), align \d+$").captures_iter(&f).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        for (var, ty) in allocas {
            // clang numbers a name declared again (`pm` -> `pm1`), and the inliner suffixes an inlined one (`inputs.i`)
            let base = var.split('.').next().unwrap_or(&var);
            let space = spaces
                .get(&var)
                .or_else(|| spaces.get(var.trim_end_matches(|c: char| c.is_ascii_digit())))
                .or_else(|| spaces.get(base))
                .or_else(|| spaces.get(base.trim_end_matches(|c: char| c.is_ascii_digit())))
                .copied()
                .flatten()
                .filter(|s| matches!(s, 1..=3));
            let Some(space) = space else { continue };
            let mut elem = ty.as_str();
            while let Some(c) = regex!(r"^\[\d+ x (.*)\]$").captures(elem) {
                elem = c.get(1).unwrap().as_str();
            }
            if !elem.ends_with('*') || elem.matches('*').count() != 1 || elem.contains("addrspace") {
                continue;
            }
            let new = format!("{} addrspace({space})*", &elem[..elem.len() - 1]);
            if let Some(g) = retype_pointer_array(&f, &var, elem, &new, &BTreeSet::new()) {
                f = g;
            }
        }
        f
    })
}

/// `f` with the array `%var` (and what's derived from it) holding `new` for `elem`, or None
/// where it's used in a way that isn't followed. `calls` are the (callee, argument) a tracked
/// value may be passed to (parameters pointer_array_params retypes the same way).
fn retype_pointer_array(f: &str, var: &str, elem: &str, new: &str, calls: &BTreeSet<(String, usize)>) -> Option<String> {
    let retype = |line: &str| line.replace(elem, new);
    let mut tracked: BTreeSet<String> = [format!("%{var}")].into();
    let mut lines: Vec<String> = f.lines().map(str::to_string).collect();
    // the values each line names, read once
    let names: Vec<BTreeSet<String>> = lines.iter().map(|l| regex!(r"%[\w.]+").find_iter(l).map(|m| m.as_str().to_string()).collect()).collect();
    let mut done = vec![false; lines.len()];
    let mut n = 0;
    // to a fixed point: a GEP's uses may come before it in the text
    loop {
        let mut changed = false;
        for i in 0..lines.len() {
            if done[i] {
                continue;
            }
            let line = lines[i].clone();
            let line = line.as_str();
            // (a parameter's own definition names it)
            if line.starts_with("define ") {
                continue;
            }
            let Some(v) = names[i].intersection(&tracked).next().cloned() else { continue };
            let indent = &line[..line.len() - line.trim_start().len()];
            let body = line.trim_start();
            if body.starts_with(&format!("{v} = alloca ")) {
                lines[i] = retype(line);
            } else if let Some(c) = regex!(r"^(%[\w.]+) = getelementptr inbounds (.*)$").captures(body) {
                let args = split_args(&c[2]);
                if args.len() < 2 || crate::abi::parts(&args[1]).2 != v {
                    return None;
                }
                lines[i] = retype(line);
                tracked.insert(c[1].to_string());
            } else if let Some(c) = regex!(r"^(%[\w.]+) = bitcast (.*) to i8\*$").captures(body) {
                if crate::abi::parts(&c[2]).2 != v {
                    return None;
                }
                // (the source only: the i8* a lifetime marker takes stays flat)
                lines[i] = format!("{indent}{} = bitcast {} to i8*", &c[1], retype(&c[2]));
            } else if let Some(c) = regex!(r"^(%[\w.]+) = load (.*)$").captures(body) {
                let args = split_args(&c[2]);
                if args.len() < 2 || args[0].trim() != elem || crate::abi::parts(&args[1]).2 != v {
                    return None;
                }
                let rest = if args.len() > 2 { format!(", {}", args[2..].join(", ")) } else { String::new() };
                lines[i] = format!("{indent}{0}.as = load {new}, {new}* {v}{rest}\n{indent}{0} = addrspacecast {new} {0}.as to {elem}", &c[1]);
            } else if let Some(c) = regex!(r"^store (.*)$").captures(body) {
                let args = split_args(&c[1]);
                let (vt, _, value) = crate::abi::parts(&args[0]);
                if args.len() < 2 || vt != elem || crate::abi::parts(&args[1]).2 != v {
                    return None;
                }
                n += 1;
                let rest = if args.len() > 2 { format!(", {}", args[2..].join(", ")) } else { String::new() };
                lines[i] = format!("{indent}%__pa{n}.{var} = addrspacecast {elem} {value} to {new}\n{indent}store {new} %__pa{n}.{var}, {new}* {v}{rest}");
            } else if let Some(c) = regex!(r#"^((?:%[\w.]+ = )?(?:tail )?call [^@]*@)("?[\w.$]+"?)\((.*)\)(.*)$"#).captures(body) {
                // passed to a parameter retyped as the array is: that argument's type
                let mut args = split_args(&c[3]);
                let mut any = false;
                for (k, a) in args.iter_mut().enumerate() {
                    let (ty, attrs, value) = crate::abi::parts(a);
                    if !tracked.contains(&value) {
                        continue;
                    }
                    if !calls.contains(&(c[2].to_string(), k)) || ty != format!("{elem}*") {
                        return None;
                    }
                    *a = format!("{new}* {}{value}", if attrs.is_empty() { String::new() } else { format!("{} ", attrs.trim()) });
                    any = true;
                }
                if !any {
                    return None;
                }
                lines[i] = format!("{indent}{}{}({}){}", &c[1], &c[2], args.join(", "), &c[4]);
            } else {
                return None;
            }
            done[i] = true;
            changed = true;
        }
        if !changed {
            break;
        }
    }
    Some(lines.join("\n") + if f.ends_with('\n') { "\n" } else { "" })
}

/// Codegen is flat, and the entry points' parameters give the address spaces back, but a
/// pointer loaded from memory has none to infer: a struct's pointer and reference fields
/// (an argument buffer's `device float *data`, `constant uint &n`) get their declared space
/// in the struct's type, and each read of one through its field's address is read in that
/// space and cast to flat, each write cast to that space and written in it, for
/// infer-address-spaces to carry on (as Xcode's types have it, probe q46 of 2026-12-15).
/// A record is found by its name (`records`), or, for a template's instances and packed
/// structs, by its layout (`layouts`, clang's dump): every layout of the type's name with its
/// size and its pointers at the IR type's pointers' offsets, agreeing on each one's space. A
/// type that can't be matched so stays flat, counted (APPLECROSS_METAL_FIELD_LOG prints the counts).
pub fn field_address_spaces(ir: &str, program: &crate::ast::Program, layouts: &std::collections::HashMap<String, crate::types::Layout>) -> String {
    let records = &program.records;
    // struct name -> (field index -> space)
    let mut spaced: std::collections::HashMap<String, Vec<(usize, u32)>> = Default::default();
    // every struct type: name -> (elements, packed)
    let defs: std::collections::HashMap<String, (Vec<String>, bool)> = regex!(r#"(?m)^%("?struct\.[^"\s]+"?) = type (<?)\{ (.*) \}>?$"#)
        .captures_iter(ir)
        .map(|c| (c[1].to_string(), (crate::text::split_args(&c[3]).into_iter().map(|e| e.trim().to_string()).collect(), &c[2] == "<")))
        .collect();
    let flat_pointer = |e: &str| e.ends_with('*') && !e.contains("addrspace") && !e.contains('(') && e.matches('*').count() == 1;
    let mut out = ir.to_string();
    let (mut by_layout, mut unmapped, mut ambiguous) = (0, 0, 0);
    for c in regex!(r#"(?m)^%("?struct\.([^"\s]+)"?) = type (<?)\{ (.*) \}>?$"#).captures_iter(ir) {
        let elems = crate::text::split_args(&c[4]).into_iter().map(|e| e.trim().to_string()).collect::<Vec<_>>();
        let packed = &c[3] == "<";
        let mut spaces = Vec::new();
        if let Some(fields) = records.get(&c[2]).filter(|f| !packed && f.len() == elems.len()) {
            for (i, (f, e)) in fields.iter().zip(&elems).enumerate() {
                let Some(a) = regex!(r"address_space\((\d)\)\)\)[^*&]*[*&]\s*$").captures(&f.ty) else { continue };
                let n: u32 = a[1].parse().unwrap();
                if matches!(n, 1..=3) && flat_pointer(e) {
                    spaces.push((i, n));
                }
            }
        }
        // (a template's own record names no spaces where its fields' types are its parameters)
        if spaces.is_empty() {
            if !elems.iter().any(|e| flat_pointer(e)) {
                continue;
            }
            match layout_spaces(&c[2], &elems, packed, &defs, layouts, program) {
                Ok(s) => {
                    spaces = s.into_iter().filter(|(i, n)| matches!(n, 1..=3) && flat_pointer(&elems[*i])).collect();
                    by_layout += !spaces.is_empty() as usize;
                }
                Err(true) => ambiguous += 1,
                Err(false) => unmapped += 1,
            }
        }
        if spaces.is_empty() {
            continue;
        }
        let new_elems: Vec<String> = elems.iter().enumerate().map(|(i, e)| match spaces.iter().find(|s| s.0 == i) {
            Some((_, n)) => format!("{} addrspace({n})*", &e[..e.len() - 1]),
            None => e.clone(),
        }).collect();
        let (open, close) = if packed { ("<{", "}>") } else { ("{", "}") };
        out = out.replace(&c[0], &format!("%{} = type {open} {} {close}", &c[1], new_elems.join(", ")));
        spaced.insert(c[1].to_string(), spaces);
    }
    if std::env::var_os("APPLECROSS_METAL_FIELD_LOG").is_some() {
        eprintln!("field_address_spaces: {} typed ({by_layout} by layout), {unmapped} unmapped, {ambiguous} ambiguous", spaced.len());
    }
    if spaced.is_empty() {
        return out;
    }
    let mut n = 0usize;
    crate::text::map_functions(&out, |f| {
        let mut fields: std::collections::HashMap<String, u32> = Default::default();
        let mut lines = Vec::new();
        for line in f.lines() {
            // the field's address: kept under a name of its own, the old name a flat view of it
            if let Some(g) = regex!(r#"^(\s+)(%[\w.]+) = getelementptr inbounds (%"?struct\.[^"\s,]+"?), [^,]+, i32 0, i32 (\d+)$"#).captures(line) {
                let st = g[3].trim_start_matches('%').to_string();
                if let Some((_, n)) = spaced.get(&st).and_then(|v| v.iter().find(|s| s.0 == g[4].parse::<usize>().unwrap())) {
                    fields.insert(g[2].to_string(), *n);
                    lines.push(line.replacen(&format!("{} = ", &g[2]), &format!("{}.as = ", &g[2]), 1));
                    continue;
                }
            }
            if let Some(l) = regex!(r"^(\s+)(%[\w.]+) = load ([^,]+)\*, [^,]+\*\* (%[\w.]+)(, .*)$").captures(line) {
                if let Some(n) = fields.get(&l[4]) {
                    let t = &l[3];
                    lines.push(format!("{}{}.as = load {t} addrspace({n})*, {t} addrspace({n})** {}.as{}", &l[1], &l[2], &l[4], &l[5]));
                    lines.push(format!("{}{} = addrspacecast {t} addrspace({n})* {}.as to {t}*", &l[1], &l[2], &l[2]));
                    continue;
                }
            }
            if let Some(st) = regex!(r"^(\s+)store (.*)$").captures(line) {
                let args = crate::text::split_args(&st[2]);
                if args.len() >= 2 {
                    let (vt, _, v) = crate::abi::parts(&args[0]);
                    let (pt, _, p) = crate::abi::parts(&args[1]);
                    if let Some(sp) = fields.get(&p).filter(|_| vt.ends_with('*') && pt == format!("{vt}*")) {
                        let t = &vt[..vt.len() - 1];
                        let rest = if args.len() > 2 { format!(", {}", args[2..].join(", ")) } else { String::new() };
                        // a constant in the space (a global's address, or an element's) stored as it is
                        let value = match typed_constant(&v, *sp) {
                            Some(c) => c,
                            None => {
                                n += 1;
                                lines.push(format!("{}%__fs{n} = addrspacecast {vt} {v} to {t} addrspace({sp})*", &st[1]));
                                format!("%__fs{n}")
                            }
                        };
                        lines.push(format!("{}store {t} addrspace({sp})* {value}, {t} addrspace({sp})** {p}.as{rest}", &st[1]));
                        continue;
                    }
                }
            }
            lines.push(line.to_string());
        }
        // a flat view of each field address, right after it, for its other uses
        let mut res = Vec::new();
        for line in lines {
            let view = regex!(r#"^(\s+)(%[\w.]+)\.as = getelementptr inbounds (%"?struct\.[^"\s,]+"?), [^,]+, i32 0, i32 (\d+)$"#).captures(&line).and_then(|g| {
                let n = fields.get(&g[2])?;
                let st = g[3].trim_start_matches('%');
                let i: usize = g[4].parse().ok()?;
                let elems = &defs.get(st)?.0;
                let flat = elems.get(i)?.clone();
                let ty = format!("{} addrspace({n})*", &flat[..flat.len() - 1]);
                Some(format!("{}{} = bitcast {ty}* {}.as to {flat}*", &g[1], &g[2], &g[2]))
            });
            res.push(line);
            if let Some(v) = view {
                res.push(v);
            }
        }
        res.join("\n") + if f.ends_with('\n') { "\n" } else { "" }
    })
}

/// A flat constant pointer that is a global's address in space `sp` (cast to flat), or an element's
/// of it, as the constant in that space.
fn typed_constant(v: &str, sp: u32) -> Option<String> {
    let v = v.trim();
    if let Some(c) = regex!(r"^addrspacecast \((.+) addrspace\((\d)\)\* (@[\w.$]+) to (.+)\*\)$").captures(v) {
        return (c[2].parse::<u32>().ok()? == sp && c[1] == c[4]).then(|| c[3].to_string());
    }
    if let Some(c) = regex!(r"^getelementptr inbounds \(([^,]+), ([^,]+)\* addrspacecast \(([^,]+) addrspace\((\d)\)\* (@[\w.$]+) to ([^,]+)\*\), (.+)\)$").captures(v) {
        if c[4].parse::<u32>().ok()? == sp && c[1] == c[2] && c[2] == c[3] && c[3] == c[6] {
            return Some(format!("getelementptr inbounds ({0}, {0} addrspace({sp})* {1}, {2})", &c[1], &c[5], &c[7]));
        }
    }
    None
}

/// An IR type's size and alignment (AIR's layout: pointers 8, a 3-vector as 4), or None for one not followed.
fn ir_size_align(t: &str, defs: &std::collections::HashMap<String, (Vec<String>, bool)>, depth: usize) -> Option<(u32, u32)> {
    let t = t.trim();
    if depth > 16 {
        return None;
    }
    if t.ends_with('*') {
        return Some((8, 8));
    }
    if let Some(c) = regex!(r"^i(\d+)$").captures(t) {
        let b: u32 = c[1].parse().ok()?;
        let n = match b { 1 | 8 => 1, 16 => 2, 32 => 4, 64 => 8, _ => return None };
        return Some((n, n));
    }
    match t {
        "half" | "bfloat" => return Some((2, 2)),
        "float" => return Some((4, 4)),
        "double" => return Some((8, 8)),
        _ => {}
    }
    if let Some(c) = regex!(r"^<(\d+) x (.+)>$").captures(t) {
        let n: u32 = c[1].parse().ok()?;
        let (s, _) = ir_size_align(&c[2], defs, depth + 1)?;
        let size = s * if n == 3 { 4 } else { n };
        return Some((size, size));
    }
    if let Some(c) = regex!(r"^\[(\d+) x (.+)\]$").captures(t) {
        let n: u32 = c[1].parse().ok()?;
        let (s, a) = ir_size_align(&c[2], defs, depth + 1)?;
        return Some((n * s, a));
    }
    let (elems, packed) = defs.get(t.trim_start_matches('%'))?;
    let (_, size, align) = ir_offsets(elems, *packed, defs, depth + 1)?;
    Some((size, align))
}

/// Each element's offset, and the struct's size and alignment.
fn ir_offsets(elems: &[String], packed: bool, defs: &std::collections::HashMap<String, (Vec<String>, bool)>, depth: usize) -> Option<(Vec<u32>, u32, u32)> {
    let (mut off, mut max) = (0u32, 1u32);
    let mut offs = Vec::new();
    for e in elems {
        let (s, a) = ir_size_align(e, defs, depth)?;
        if !packed {
            off = off.div_ceil(a) * a;
            max = max.max(a);
        }
        offs.push(off);
        off += s;
    }
    let size = if packed { off } else { off.div_ceil(max) * max };
    Some((offs, size, if packed { 1 } else { max }))
}

/// For an IR struct type with no record of its name, its pointer fields' spaces (index, space; 0 for
/// none) from the layouts of its name (a template's instances): those of its size whose pointers and
/// references are at its pointers' offsets, all agreeing. Err(true) where they disagree, Err(false)
/// where none fits.
fn layout_spaces(name: &str, elems: &[String], packed: bool, defs: &std::collections::HashMap<String, (Vec<String>, bool)>, layouts: &std::collections::HashMap<String, crate::types::Layout>, program: &crate::ast::Program) -> Result<Vec<(usize, u32)>, bool> {
    let base = regex!(r"(?:\.\d+)+$").replace(name, "").to_string();
    // codegen's layouts are flat: a field's space is the one its template declares, by name, where
    // the template has no specialization of its own and the field's type names its space
    if program.specialized_templates.contains(&base) {
        return Err(false);
    }
    let declared = program.template_records.get(&base);
    let Some((offs, size, _)) = ir_offsets(elems, packed, defs, 0) else { return Err(false) };
    // a pointer (not to a pointer or a function), whatever its space
    let pointer = |t: &str| {
        let t = regex!(r"addrspace\(\d\)|__attribute__\(\(address_space\(\d\)\)\)").replace_all(t.trim(), "");
        (t.ends_with('*') || t.ends_with('&')) && t.matches(['*', '&']).count() == 1 && !t.contains('(')
    };
    let ptrs: Vec<(usize, u32)> = elems.iter().enumerate().filter(|(_, e)| pointer(e) && e.ends_with('*')).map(|(i, _)| (i, offs[i])).collect();
    let mut found: Option<std::collections::BTreeMap<u32, u32>> = None;
    for (lname, l) in layouts {
        if l.size != size || lname.split('<').next().unwrap_or("").trim() != base {
            continue;
        }
        let mut map = std::collections::BTreeMap::new();
        for (o, ty, fname) in &l.fields {
            if pointer(ty) {
                let sp = regex!(r"address_space\((\d)\)")
                    .captures(ty)
                    .map(|c| c[1].parse::<u32>().unwrap())
                    .or_else(|| {
                        let f = declared?.iter().find(|f| &f.name == fname)?;
                        regex!(r"address_space\((\d)\)\)\)[^*&]*[*&]\s*$").captures(&f.ty).map(|c| c[1].parse::<u32>().unwrap())
                    })
                    .unwrap_or(0);
                map.insert(*o, sp);
            }
        }
        if map.keys().copied().collect::<Vec<_>>() != ptrs.iter().map(|p| p.1).collect::<Vec<_>>() {
            continue;
        }
        match &found {
            None => found = Some(map),
            Some(f) if *f != map => return Err(true),
            _ => {}
        }
    }
    let Some(map) = found else { return Err(false) };
    Ok(ptrs.into_iter().map(|(i, o)| (i, map[&o])).collect())
}

/// Constant buffers are immutable to Xcode's alias analysis (`constant_memory_immutable`), so
/// its attribute inference ignores loads from them (not from program-scope constants, which
/// count as reads): for
/// O2 each such load's TBAA tag is a copy marked immutable (TBAA's fourth operand), which
/// LLVM's own analysis honours, and an untagged one gets an immutable tag of a type of its
/// own. A copy of a buffer (a memcpy) keeps its tags: one tag covers both its ends, and
/// InstCombine deletes a copy into what it takes for constant memory.
/// `restore_constant_tbaa` puts the original tags back.
pub fn constant_tbaa(ir: &str) -> String {
    let nodes: std::collections::HashMap<String, String> = regex!(r"(?m)^!(\d+) = !\{(![0-9]+, ![0-9]+, i64 \d+)\}$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let mut next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
    let mut made: std::collections::BTreeMap<String, usize> = Default::default();
    let untagged = next;
    let mut any_untagged = false;
    next += 3;
    let out = crate::text::map_functions(ir, |f| {
        let defs: std::collections::HashMap<&str, &str> = regex!(r"(?m)^\s+(%[\w.]+) = (?:getelementptr|bitcast|addrspacecast) (.*)$").captures_iter(f).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
        // what a pointer is based on, through GEPs and casts (a global's name, or with one in it)
        let base = |p: &str| {
            let mut p = p.to_string();
            for _ in 0..64 {
                if p.contains('@') {
                    break;
                }
                let Some(d) = defs.get(p.as_str()) else { break };
                let Some(c) = regex!(r"\* ([%@][\w.$]+)").captures(d) else { return if d.contains('@') { "@".to_string() } else { p } };
                p = c[1].to_string();
            }
            p
        };
        regex!(r"(?m)^(\s+%[\w.]+ = load [^,]+, [^,]* addrspace\(2\)\* ([^,]+)[^\n]*?)$").replace_all(f, |c: &Captures| {
            let line = &c[1];
            if base(c[2].trim()).contains('@') {
                return line.to_string();
            }
            if let Some(t) = regex!(r", !tbaa !(\d+)").captures(line) {
                let Some(_) = nodes.get(&t[1]) else { return line.to_string() };
                let n = *made.entry(t[1].to_string()).or_insert_with(|| {
                    next += 1;
                    next - 1
                });
                return line.replacen(&t[0], &format!(", !tbaa !{n}"), 1);
            }
            any_untagged = true;
            format!("{line}, !tbaa !{untagged}")
        })
        .to_string()
    });
    let mut out = out.trim_end().to_string() + "\n";
    for (old, new) in &made {
        out += &format!("!{new} = !{{{}, i64 1}}\n", nodes[old]);
    }
    if any_untagged {
        let root = regex!(r#"(?m)^!(\d+) = !\{!"Simple C\+\+ TBAA"\}$"#).captures(&out).map(|c| c[1].to_string());
        let root = root.unwrap_or_else(|| {
            out += &format!("!{} = !{{!\"Simple C++ TBAA\"}}\n", untagged + 2);
            (untagged + 2).to_string()
        });
        out += &format!("!{untagged} = !{{!{t}, !{t}, i64 0, i64 1}}\n!{t} = !{{!\"msl.untagged\", !{root}, i64 0}}\n", t = untagged + 1);
    }
    out
}

/// `constant_tbaa`'s tags back to mutable ones, by content (opt renumbers metadata): a
/// load tagged with an immutable copy gets the original tag where it is still there, and
/// a copy whose original is gone becomes it; the untagged lose their tag.
pub fn restore_constant_tbaa(ir: &str) -> String {
    let untagged_type = regex!(r#"(?m)^!(\d+) = !\{!"msl\.untagged", ![0-9]+, i64 0\}\n"#).captures(ir).map(|c| (c[0].to_string(), c[1].to_string()));
    let mut ir = ir.to_string();
    if let Some((line, t)) = &untagged_type {
        let tags: Vec<String> = regex!(r"(?m)^!(\d+) = !\{!(\d+), !(\d+), i64 0, i64 1\}$").captures_iter(&ir).filter(|c| c[2] == *t && c[3] == *t).map(|c| c[1].to_string()).collect();
        for tag in &tags {
            ir = regex!(r", !tbaa !(\d+)").replace_all(&ir, |c: &Captures| if c[1] == *tag { String::new() } else { c[0].to_string() }).to_string();
            ir = ir.replace(&format!("!{tag} = !{{!{t}, !{t}, i64 0, i64 1}}\n"), "");
        }
        ir = ir.replace(line.as_str(), "");
    }
    let plain: std::collections::HashMap<String, String> = regex!(r"(?m)^!(\d+) = !\{(![0-9]+, ![0-9]+, i64 \d+)\}$").captures_iter(&ir).map(|c| (c[2].to_string(), c[1].to_string())).collect();
    let mut map = std::collections::HashMap::new();
    for c in regex!(r"(?m)^!(\d+) = !\{(![0-9]+, ![0-9]+, i64 \d+), i64 1\}$").captures_iter(&ir) {
        if let Some(p) = plain.get(&c[2]) {
            map.insert(c[1].to_string(), p.clone());
        }
    }
    let ir = regex!(r"!tbaa !(\d+)").replace_all(&ir, |c: &Captures| match map.get(&c[1]) {
        Some(o) => format!("!tbaa !{o}"),
        None => c[0].to_string(),
    });
    regex!(r"(?m)^!(\d+) = !\{(![0-9]+, ![0-9]+, i64 \d+), i64 1\}\n").replace_all(&ir, |c: &Captures| if map.contains_key(&c[1]) { String::new() } else { format!("!{} = !{{{}}}\n", &c[1], &c[2]) }).to_string()
}

/// `constant_loads_invariant`'s marks go (Xcode's modules have none).
pub fn strip_invariant_loads(ir: &str) -> String {
    regex!(r", !invariant\.load !\d+").replace_all(ir, "").to_string()
}

/// The scopes O2 carried (`xcode_alias_scopes` writes them again from what O2 left).
pub fn strip_alias_scopes(ir: &str) -> String {
    regex!(r", !(?:alias\.scope|noalias) !\d+").replace_all(ir, "").to_string()
}

/// The inliner's scope declarations: Xcode's modules have none (and they would
/// keep opt from inferring argmemonly).
pub fn drop_scope_decls(ir: &str) -> String {
    let ir = regex!(r"(?m)^\s*(?:tail )?call void @llvm\.experimental\.noalias\.scope\.decl\(metadata !\d+\)(?: #\d+)?\n").replace_all(ir, "");
    regex!(r"(?m)^(?:; Function Attrs: .*\n)?declare void @llvm\.experimental\.noalias\.scope\.decl\(metadata\).*\n").replace_all(&ir, "").to_string()
}

/// Xcode's handles are types of their own to TBAA: the handle a texture or sampler
/// holds is `__metal_texture_2d_t`, `__metal_sampler_t` (the AIR type's name), where ours,
/// a pointer, is `any pointer`; a copy of the object (a sampler passed by value) has
/// the handle's type in its !tbaa.struct too.
pub fn handle_tbaa(ir: &str) -> String {
    // the C++ class -> the handle it holds
    let handles: std::collections::HashMap<String, String> = regex!(r#"(?m)^%"struct\.metal::(\w+?)(?:\.\d+)?" = type \{ %struct\.(_\w+_t) addrspace\(\d\)\* \}$"#).captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let (Some(any), Some(char_id)) = (
        regex!(r#"(?m)^!(\d+) = !\{!"any pointer", !\d+, i64 0\}$"#).captures(ir).map(|c| c[1].to_string()),
        regex!(r#"(?m)^!(\d+) = !\{!"omnipotent char", !\d+, i64 0\}$"#).captures(ir).map(|c| c[1].to_string()),
    ) else {
        return ir.to_string();
    };
    if handles.is_empty() {
        return ir.to_string();
    }
    let mut next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
    let mut nodes = String::new();
    // handle -> (scalar type node, access tag node), for each handle the module's classes hold
    let mut made: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for h in handles.values() {
        made.entry(h.clone()).or_insert_with(|| {
            let (t, g) = (next, next + 1);
            next += 2;
            nodes += &format!("!{t} = !{{!\"__metal{h}\", !{char_id}, i64 0}}\n!{g} = !{{!{t}, !{t}, i64 0}}\n");
            (t, g)
        });
    }
    // the classes' struct-path nodes: their one field becomes the handle's type
    let mut classes: std::collections::HashMap<String, String> = Default::default();
    let mut out = String::with_capacity(ir.len());
    for line in ir.lines() {
        if let Some(c) = Regex::new(&format!(r#"^!(\d+) = !\{{!"_ZTSN5metal(\d+)(\w+)", !{any}, i64 0\}}$"#)).unwrap().captures(line) {
            let len: usize = c[2].parse().unwrap_or(0);
            if let Some(h) = c[3].get(..len).and_then(|class| handles.get(class)) {
                let t = made[h].0;
                classes.insert(c[1].to_string(), h.clone());
                out += &line.replacen(&format!("!{any}, i64 0}}"), &format!("!{t}, i64 0}}"), 1);
                out.push('\n');
                continue;
            }
        }
        out += line;
        out.push('\n');
    }
    // access tags through them
    let out = Regex::new(&format!(r"(?m)^!(\d+) = !\{{!(\d+), !{any}, i64 0\}}$")).unwrap().replace_all(&out, |c: &Captures| match classes.get(&c[2]) {
        Some(h) => format!("!{} = !{{!{}, !{}, i64 0}}", &c[1], &c[2], made[h].0),
        None => c[0].to_string(),
    });
    // copies of the objects: a !tbaa.struct of the handle's type
    let out = crate::text::map_functions(&out, |f| {
        let casts: std::collections::HashMap<&str, &str> = regex!(r#"(?m)^\s+(%[\w.]+) = bitcast %"struct\.metal::(\w+?)(?:\.\d+)?"\* "#).captures_iter(f).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
        regex!(r"(?m)^(\s+(?:tail )?call void @llvm\.memcpy\.p0i8\.p0i8\.i64\(i8\* [^%\n]*(%[\w.]+), i8\* [^%\n]*(%[\w.]+), i64 8, [^)]*\)), !tbaa\.struct !\d+$").replace_all(f, |c: &Captures| {
            let class = casts.get(&c[2]).or(casts.get(&c[3]));
            match class.and_then(|k| handles.get(*k)) {
                Some(h) => {
                    let g = made[h].1;
                    let n = next;
                    next += 1;
                    nodes += &format!("!{n} = !{{i64 0, i64 8, !{g}}}\n");
                    format!("{}, !tbaa.struct !{n}", &c[1])
                }
                None => c[0].to_string(),
            }
        })
        .to_string()
    });
    out.trim_end().to_string() + "\n" + &nodes
}

/// clang 15's TBAA gives a vector access the type `omnipotent char`; Xcode's
/// gives it the element's scalar type (float4 -> "float") through a pointer or an
/// array element (a matrix's column), but keeps `omnipotent char` for a struct's
/// vector field read as such (`c.texel_size`); a vector field of a struct copy's
/// !tbaa.struct has the element type too. `structs`: each record's struct-copy fields
/// (offset, size, the element type of a vector field).
pub fn vector_tbaa(ir: &str, structs: &[Vec<(u32, u32, Option<String>)>]) -> String {
    let node = regex!(r#"(?m)^!(\d+) = !\{!"omnipotent char", !(\d+), i64 0\}$"#);
    let Some(c) = node.captures(ir) else { return ir.to_string() };
    let char_id = c[1].to_string();
    let char_tag: BTreeSet<String> = Regex::new(&format!(r"(?m)^!(\d+) = !\{{!{char_id}, !{char_id}, i64 0\}}$")).unwrap().captures_iter(ir).map(|c| c[1].to_string()).collect();
    if char_tag.is_empty() {
        return ir.to_string();
    }
    let mut next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
    let mut tags: std::collections::HashMap<&str, usize> = Default::default();
    let mut nodes = String::new();
    let access = regex!(r"^\s+(?:(?:%[\w.]+ = )?load (?:volatile )?<\d+ x (\w+)>, |store (?:volatile )?<\d+ x (\w+)> ).*, !tbaa !(\d+)");
    // the function's struct field addresses (a GEP into a struct by field numbers alone)
    let mut fields: BTreeSet<String> = BTreeSet::new();
    let lines: Vec<String> = ir
        .lines()
        .map(|line| {
            if line.starts_with("define ") {
                fields.clear();
            }
            if let Some(g) = regex!(r#"^\s+(%[\w.]+) = getelementptr inbounds (?:%struct\.[\w.]+|%"struct\.[^"]+"), [^,]+, (?:i32 \d+(?:, )?)+$"#).captures(line) {
                fields.insert(g[1].to_string());
            }
            let Some(c) = access.captures(line) else { return line.to_string() };
            if regex!(r"<\d+ x \w+>(?: addrspace\(\d+\))?\* (%[\w.]+), align").captures(line).is_some_and(|p| fields.contains(&p[1])) {
                return line.to_string();
            }
            let elem = c.get(1).or(c.get(2)).unwrap().as_str();
            let name = match elem {
                "float" => "float",
                "half" => "half",
                "bfloat" => "bfloat",
                "i32" => "int",
                "i16" => "short",
                "i64" => "long",
                _ => return line.to_string(),
            };
            if !char_tag.contains(&c[3]) {
                return line.to_string();
            }
            let tag = *tags.entry(name).or_insert_with(|| {
                let (t, g) = (next, next + 1);
                next += 2;
                nodes += &format!("!{t} = !{{!\"{name}\", !{char_id}, i64 0}}\n!{g} = !{{!{t}, !{t}, i64 0}}\n");
                g
            });
            line.replacen(&format!("!tbaa !{}", &c[3]), &format!("!tbaa !{tag}"), 1)
        })
        .collect();
    let mut ir = lines.join("\n") + "\n";
    // struct copies: a node that is exactly one record's fields
    let tbaa_struct = regex!(r"(?m)^!(\d+) = !\{((?:i64 \d+, i64 \d+, !\d+(?:, )?)+)\}$");
    let mut edits = Vec::new();
    for c in tbaa_struct.captures_iter(&ir) {
        let items: Vec<(u32, u32, String)> = regex!(r"i64 (\d+), i64 (\d+), !(\d+)").captures_iter(&c[2]).map(|f| (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].to_string())).collect();
        // (records with a vector field: one without has nothing to give a copy)
        let matching: Vec<&Vec<(u32, u32, Option<String>)>> =
            structs.iter().filter(|r| r.iter().any(|x| x.2.is_some()) && r.len() == items.len() && r.iter().zip(&items).all(|(a, b)| a.0 == b.0 && a.1 == b.1)).collect();
        let Some(r) = matching.first() else { continue };
        if matching.iter().any(|m| m.iter().map(|x| &x.2).ne(r.iter().map(|x| &x.2))) {
            continue;
        }
        let mut changed = false;
        let mut parts = Vec::new();
        for ((off, size, tag), (_, _, elem)) in items.iter().zip(r.iter()) {
            let name = match elem.as_deref() {
                Some("float") => "float",
                Some("half") => "half",
                Some("bfloat") => "bfloat",
                Some("int") | Some("uint") => "int",
                Some("short") | Some("ushort") => "short",
                Some("long") | Some("ulong") => "long",
                _ => "",
            };
            if !name.is_empty() && char_tag.contains(tag) {
                let t = *tags.entry(name).or_insert_with(|| {
                    let (t, g) = (next, next + 1);
                    next += 2;
                    nodes += &format!("!{t} = !{{!\"{name}\", !{char_id}, i64 0}}\n!{g} = !{{!{t}, !{t}, i64 0}}\n");
                    g
                });
                parts.push(format!("i64 {off}, i64 {size}, !{t}"));
                changed = true;
            } else {
                parts.push(format!("i64 {off}, i64 {size}, !{tag}"));
            }
        }
        if changed {
            edits.push((c[0].to_string(), format!("!{} = !{{{}}}", &c[1], parts.join(", "))));
        }
    }
    // struct type nodes: a vector field's type is its element's (a char field stays char, so only
    // where one record's layout has a vector at each such offset)
    let desc = regex!(r#"(?m)^!(\d+) = !\{!"(_ZTS[^"]*)", ((?:!\d+, i64 \d+(?:, )?)+)\}$"#);
    for c in desc.captures_iter(&ir) {
        let fields: Vec<(String, u32)> = regex!(r"!(\d+), i64 (\d+)").captures_iter(&c[3]).map(|f| (f[1].to_string(), f[2].parse().unwrap())).collect();
        if !fields.iter().any(|(t, _)| *t == char_id) {
            continue;
        }
        // the records laid out exactly so (the same fields at the same offsets), each one's element type at each
        // char field (None: not a vector there, which keeps the node as it is)
        let elems = |r: &Vec<(u32, u32, Option<String>)>| -> Option<Vec<Option<String>>> {
            if r.len() != fields.len() {
                return None;
            }
            fields.iter().map(|(t, off)| {
                let f = r.iter().find(|x| x.0 == *off)?;
                Some(if *t == char_id { f.2.clone() } else { None })
            }).collect()
        };
        let found: Vec<Vec<Option<String>>> = structs.iter().filter_map(elems).collect();
        let Some(first) = found.first() else { continue };
        if found.iter().any(|f| f != first) || fields.iter().zip(first).any(|((t, _), e)| *t == char_id && e.is_none()) {
            continue;
        }
        // (a vector field keeps `omnipotent char` unless the module reads into it through this struct:
        // an access tag on this node at its offset, as `s.v.x` gives; Xcode's GPUImage3 and MetalPetal
        // uniforms, read as whole vectors, keep it, 2026-12-21)
        let accessed: BTreeSet<u32> = Regex::new(&format!(r"(?m)^!\d+ = !\{{!{}, !\d+, i64 (\d+)\}}$", &c[1])).unwrap().captures_iter(&ir).filter_map(|a| a[1].parse().ok()).collect();
        let mut parts = Vec::new();
        for ((t, off), elem) in fields.iter().zip(first) {
            // (anywhere in the field: up to the next field, or a float4's 16 bytes for the last)
            let end = fields.iter().map(|f| f.1).filter(|o| o > off).min().unwrap_or(off + 16);
            let elem = if accessed.range(*off..end).next().is_some() { elem.clone() } else { None };
            let name = match elem.as_deref() {
                Some("float") => "float",
                Some("half") => "half",
                Some("bfloat") => "bfloat",
                Some("int") | Some("uint") => "int",
                Some("short") | Some("ushort") => "short",
                Some("long") | Some("ulong") => "long",
                _ => "",
            };
            let ty = if name.is_empty() {
                t.clone()
            } else if let Some(n) = Regex::new(&format!(r#"(?m)^!(\d+) = !\{{!"{name}", !{char_id}, i64 0\}}$"#)).unwrap().captures(&ir) {
                n[1].to_string()
            } else {
                let g = *tags.entry(name).or_insert_with(|| {
                    let (t, g) = (next, next + 1);
                    next += 2;
                    nodes += &format!("!{t} = !{{!\"{name}\", !{char_id}, i64 0}}\n!{g} = !{{!{t}, !{t}, i64 0}}\n");
                    g
                });
                (g - 1).to_string()
            };
            parts.push(format!("!{ty}, i64 {off}"));
        }
        edits.push((c[0].to_string(), format!("!{} = !{{!\"{}\", {}}}", &c[1], &c[2], parts.join(", "))));
    }
    for (a, b) in edits {
        ir = ir.replacen(&a, &b, 1);
    }
    ir + &nodes
}

/// Xcode lowers conversions between integers and floats, and between float
/// vectors, to air.convert calls after optimisation (a scalar fpext or fptrunc
/// stays); the declarations follow the module's others.
pub fn air_conversions(ir: &str) -> String {
    convert(ir, false)
}

/// What Xcode's front end converts as it emits the user's code: scalars, in the
/// user's own functions (not our stdlib's, whose conversions fold once inlined).
pub fn user_scalar_conversions(ir: &str) -> String {
    convert(ir, true)
}

fn convert(ir: &str, user_scalars: bool) -> String {
    fn name(t: &str) -> Option<String> {
        let (n, e) = match regex!(r"^<(\d+) x (\w+)>$").captures(t) {
            Some(c) => (Some(c[1].to_string()), c[2].to_string()),
            None => (None, t.to_string()),
        };
        let e = match e.as_str() {
            "float" => "f32".to_string(),
            "half" => "f16".to_string(),
            "bfloat" => "bf16".to_string(),
            i if regex!(r"^i\d+$").is_match(i) => i.to_string(),
            _ => return None,
        };
        Some(n.map(|n| format!("v{n}{e}")).unwrap_or(e))
    }
    let conv = regex!(r"^(\s+)(%[\w.]+) = (sitofp|uitofp|fptosi|fptoui|fpext|fptrunc) (<\d+ x \w+>|\w+) (%[\w.]+) to (<\d+ x \w+>|\w+)$");
    let mut decls: Vec<String> = Vec::new();
    let mut user = !user_scalars;
    // the bools a logical not takes, by function (probe q42 of 2026-12-15): an xor, or, where it is a condition, a branch
    // whose targets clang has swapped, its true edge going to a label of the false side
    let mut negated: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut fns = 0;
    for l in ir.lines() {
        if l.starts_with("define ") {
            fns += 1;
        } else if let Some(c) = regex!(r"^\s+%lnot[\w.]* = xor i1 (%tobool[\w.]*), true$").captures(l) {
            negated.insert((fns, c[1].to_string()));
        } else if let Some(c) = regex!(r"^\s+br i1 (%tobool[\w.]*), label %(?:if\.else|if\.end|cond\.false|while\.end|for\.end|for\.cond\.cleanup|do\.end|land\.end|lor\.rhs|lor\.lhs\.false)\d*, label ").captures(l) {
            negated.insert((fns, c[1].to_string()));
        }
    }
    let mut fns = 0;
    let lines: Vec<String> = ir
        .lines()
        .map(|l| {
            if l.starts_with("define ") {
                fns += 1;
            }
            if user_scalars && l.starts_with("define ") {
                user = !regex!(r"@\x22?(?:_ZN5metal|_ZNK5metal|_ZZN5metal|__msl|_ZN11__air_entry)").is_match(l);
            }
            // a float the user's code takes as a bool: clang compares it with 0 (%tobool), Xcode converts it; a
            // half as a float, unless a logical not takes it (probes q41 and q42 of 2026-12-15); a bfloat as itself
            if user_scalars && user {
                if let Some(c) = regex!(r"^(\s+)(%tobool[\w.]*) = fcmp (?:fast )?une (float|half|bfloat) (%[\w.]+), (?:0\.000000e\+00|0xH0000|0xR0000)$").captures(l) {
                    let (ind, b, t, v) = (&c[1], &c[2], &c[3], &c[4]);
                    let mut decl = |t: &str| {
                        let f = format!("air.convert.u.i1.f.{}", name(t).unwrap());
                        let d = format!("declare i1 @{f}({t})");
                        if !decls.contains(&d) {
                            decls.push(d);
                        }
                        f
                    };
                    if t == "half" && !negated.contains(&(fns, b.to_string())) {
                        let f = decl("float");
                        return format!("{ind}{b}.ext = fpext half {v} to float\n{ind}{b} = tail call i1 @{f}(float {b}.ext)");
                    }
                    let f = decl(t);
                    return format!("{ind}{b} = tail call i1 @{f}({t} {v})");
                }
            }
            let Some(c) = conv.captures(l) else { return l.to_string() };
            let (op, src, v, dst) = (&c[3], &c[4], &c[5], &c[6]);
            if matches!(op, "fpext" | "fptrunc") && !src.starts_with('<') || !user || user_scalars && (src.starts_with('<') || dst.starts_with('<')) {
                return l.to_string();
            }
            let (Some(sn), Some(dn)) = (name(src), name(dst)) else { return l.to_string() };
            let (sk, dk) = match op {
                "sitofp" => ("s", "f"),
                "uitofp" => ("u", "f"),
                "fptosi" => ("f", "s"),
                "fptoui" => ("f", "u"),
                _ => ("f", "f"),
            };
            let f = format!("air.convert.{dk}.{dn}.{sk}.{sn}");
            let decl = format!("declare {dst} @{f}({src})");
            if !decls.contains(&decl) {
                decls.push(decl);
            }
            let fast = if dk == "f" { "fast " } else { "" };
            format!("{}{} = tail call {fast}{dst} @{f}({src} {v})", &c[1], &c[2])
        })
        .collect();
    let mut ir = lines.join("\n") + "\n";
    let existing: BTreeSet<String> = regex!(r"(?m)^declare .*? @([\w.]+)\(").captures_iter(&ir).map(|c| c[1].to_string()).collect();
    let mut new: Vec<&String> = decls.iter().filter(|d| !existing.contains(regex!(r"@([\w.]+)\(").captures(d).unwrap().get(1).unwrap().as_str())).collect();
    // Xcode's front end converts scalars itself; vectors come later; among
    // each, in the order their first calls come (a probe with both half3
    // conversions in one function)
    let first = |d: &String| {
        let name = regex!(r"@([\w.]+)\(").captures(d).unwrap()[1].to_string();
        Regex::new(&format!(r"(?m)^\s.*\bcall .*@{}\(", regex::escape(&name))).unwrap().find(&ir).map_or(usize::MAX, |m| m.start())
    };
    new.sort_by_key(|d| (d.starts_with("declare <"), first(d)));
    // Each after the first function that calls it, as Xcode's front end
    // declares a conversion when it first emits one (probes of 2026-12-07:
    // a half3 conversion declared between the fragment functions using and
    // not using it); one no function calls, after the last function.
    let mut places: Vec<(usize, &String)> = Vec::new();
    for d in new {
        let name = regex!(r"@([\w.]+)\(").captures(d).unwrap()[1].to_string();
        let call = Regex::new(&format!(r"(?m)^\s.*\bcall .*@{}\(", regex::escape(&name))).unwrap();
        let at = match call.find(&ir) {
            Some(m) => ir[m.end()..].find("\n}\n").map(|i| m.end() + i + 3).unwrap_or(ir.len()),
            None => ir.rfind("\n}\n").map(|i| i + 3).into_iter().chain(ir.rfind("\ndeclare ").map(|i| i + 1 + ir[i + 1..].find('\n').unwrap() + 1)).max().unwrap_or(ir.len()),
        };
        places.push((at, d));
    }
    // from the back, so earlier insertions keep their places; declares sharing a place keep their order
    places.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut i = 0;
    while i < places.len() {
        let at = places[i].0;
        let mut j = i;
        while j < places.len() && places[j].0 == at {
            j += 1;
        }
        let text: String = places[i..j].iter().map(|p| format!("\n{}\n", p.1)).collect();
        ir.insert_str(at, &text);
        i = j;
    }
    ir
}

/// Loads and stores of vectors tagged as Xcode tags them up to AIR 2.8: with the
/// `omnipotent char` access tag, whatever the element (probes of 2026-12-07:
/// float4 and int4 buffers and a thread int4; clang 15 tags them by their
/// element). From AIR 2.9 Xcode keeps the element's type (probe q48 of 2026-12-19), and
/// the driver doesn't call this.
pub fn vector_access_tbaa(ir: &str) -> String {
    let Some(c) = regex!(r#"(?m)^(!\d+) = !\{!"omnipotent char", !\d+, i64 0\}$"#).captures(ir) else { return ir.to_string() };
    let char_node = c[1].to_string();
    let access = Regex::new(&format!(r"(?m)^(!\d+) = !\{{{0}, {0}, i64 0\}}$", regex::escape(&char_node))).unwrap().captures(ir).map(|c| c[1].to_string());
    let (access, mut ir) = match access {
        Some(a) => (a, ir.to_string()),
        None => {
            let next = regex!(r"(?m)^!(\d+) = ").captures_iter(ir).map(|c| c[1].parse::<usize>().unwrap()).max().map_or(0, |n| n + 1);
            let at = ir.rfind("\n!").map(|i| i + 1 + ir[i + 1..].find('\n').map_or(ir.len() - i - 1, |j| j + 1)).unwrap_or(ir.len());
            let mut s = ir.to_string();
            s.insert_str(at, &format!("!{next} = !{{{char_node}, {char_node}, i64 0}}\n"));
            (format!("!{next}"), s)
        }
    };
    // (a vector access whose tag is a scalar of another width than its element keeps that tag: the
    // optimizer made it a vector, `long` on a `<2 x i32>`, `any pointer` on a `<4 x half>`, `int` on a
    // `<2 x half>`; one of the element's width, `half` on a `<2 x i16>` too, is `omnipotent char`, as
    // Xcode's output has it, 2026-12-20)
    let names: std::collections::HashMap<String, String> = regex!(r#"(?m)^(!\d+) = !\{!"([^"]*)", !\d+, i64 0\}$"#).captures_iter(&ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let tags: std::collections::HashMap<String, String> = regex!(r"(?m)^(!\d+) = !\{(!\d+), (!\d+), i64 0\}$")
        .captures_iter(&ir)
        .filter(|c| c[2] == c[3])
        .filter_map(|c| names.get(&c[2]).map(|n| (c[1].to_string(), n.clone())))
        .collect();
    let width = |t: &str| -> Option<u32> {
        match t {
            "i8" => Some(1),
            "half" | "bfloat" | "i16" | "short" | "__bf16" => Some(2),
            "float" | "i32" | "int" => Some(4),
            "double" | "i64" | "long" | "long long" | "any pointer" => Some(8),
            _ => None,
        }
    };
    let vector = regex!(r"(?m)^(\s+(?:%[\w.]+ = )?(?:load|store) (?:volatile )?<\d+ x ([^>]+)>.*?), !tbaa (!\d+)");
    ir = vector
        .replace_all(&ir, |c: &regex::Captures| {
            let tag = tags.get(&c[3]).map(String::as_str);
            match (tag.and_then(|n| width(n)), width(&c[2])) {
                (Some(a), Some(b)) if a != b => c[0].to_string(),
                _ => format!("{}, !tbaa {access}", &c[1]),
            }
        })
        .to_string();
    ir
}


/// Metal 3.2's coherent buffers (probes7 q25): each load and store through a `coherent(system)` or
/// `coherent(device)` parameter of an entry point, and the pointers derived from it, is AIR's call
/// `air.load.<scope>_coherent[.volatile].<T>.p1<T>` / `air.store...`, `.volatile` where the parameter
/// is; the parameter's metadata is a buffer's as before. `coherent`: (entry, parameter index, scope,
/// volatile). Runs where the entry's accesses are SSA values of its parameters (after O2's first pass).
pub fn coherent_accesses(ir: &str, coherent: &[(String, usize, String, bool)]) -> Result<String, String> {
    if coherent.is_empty() {
        return Ok(ir.to_string());
    }
    let mut out = ir.to_string();
    let mut declares: Vec<String> = Vec::new();
    let mut placed_all: Vec<String> = Vec::new();
    let mut placed = 0;
    let suffix = |t: &str| -> Option<String> {
        match t {
            "float" => Some("f32".into()),
            "half" => Some("f16".into()),
            _ if regex!(r"^i(8|16|32|64)$").is_match(t) => Some(t.to_string()),
            _ => None,
        }
    };
    let mut entries: Vec<&str> = coherent.iter().map(|c| c.0.as_str()).collect();
    entries.dedup();
    for entry in entries {
        let Some((sig, body)) = crate::text::find_define(&out, entry) else { return Err(format!("coherent: no function {entry}")) };
        let (sig, body) = (sig.to_string(), body.to_string());
        let (sig, body) = (sig.as_str(), body.as_str());
        let args: Vec<String> = split_args(sig).iter().map(|a| a.rsplit(' ').next().unwrap_or("").to_string()).collect();
        // each coherent parameter's pointers: (value, scope, volatile)
        let mut derived: Vec<(String, String, bool)> = Vec::new();
        for (_, k, scope, vol) in coherent.iter().filter(|c| c.0 == entry) {
            let a = args.get(*k).ok_or_else(|| format!("coherent: {entry} has no parameter {k}"))?;
            derived.push((a.clone(), scope.clone(), *vol));
        }
        let of = |v: &str, d: &[(String, String, bool)]| d.iter().find(|x| x.0 == v).map(|x| (x.1.clone(), x.2));
        loop {
            let before = derived.len();
            for c in regex!(r"(?m)^\s*(%[\w.]+) = (?:getelementptr|bitcast|addrspacecast|select|phi)\b(.*)$").captures_iter(body) {
                if derived.iter().any(|x| x.0 == c[1]) {
                    continue;
                }
                let srcs: Vec<(String, bool)> = regex!(r"%[\w.]+").find_iter(&c[2]).filter_map(|m| of(m.as_str(), &derived)).collect();
                if let Some(first) = srcs.first() {
                    if srcs.iter().any(|s| s != first) {
                        return Err(format!("coherent: {} in {entry} mixes coherent buffers of different kinds", &c[1]));
                    }
                    derived.push((c[1].to_string(), first.0.clone(), first.1));
                }
            }
            if derived.len() == before {
                break;
            }
        }
        let mut fail = None;
        let name = |scope: &str, vol: bool, t: &str| format!("{scope}_coherent{}.{t}.p1{t}", if vol { ".volatile" } else { "" });
        // (a volatile access keeps the flat pointer InferAddressSpaces leaves it: cast back to the
        // buffer's space for the call, which the next InferAddressSpaces folds)
        let mut casts = 0;
        let mut ptr = |ind: &str, t: &str, space: &str, v: &str| -> (String, String) {
            if !space.is_empty() {
                return (String::new(), v.to_string());
            }
            casts += 1;
            let n = format!("%coherent.{casts}");
            (format!("{ind}{n} = addrspacecast {t}* {v} to {t} addrspace(1)*\n"), n)
        };
        let body2 = replace_all(body, regex!(r"(?m)^(\s*)(%[\w.]+) = load (?:volatile )?(\w+), (\w+)( addrspace\(1\))?\* (%[\w.]+)(?:, align (\d+))?[^\n]*$"), |c| {
            let Some((scope, vol)) = of(&c[6], &derived) else { return c[0].to_string() };
            let Some(t) = suffix(&c[3]) else {
                fail.get_or_insert(format!("coherent: a load of {} in {entry}", &c[3]));
                return c[0].to_string();
            };
            let n = name(&scope, vol, &t);
            let d = format!("declare {} @air.load.{n}({} addrspace(1)*)", &c[3], &c[3]);
            if !declares.contains(&d) {
                declares.push(d);
            }
            let (cast, p) = ptr(&c[1], &c[3], c.get(5).map_or("", |m| m.as_str()), &c[6]);
            let align = c.get(7).map_or(String::new(), |a| format!(" align {}", a.as_str()));
            format!("{cast}{}{} = tail call {} @air.load.{n}({} addrspace(1)* nonnull{align} {p})", &c[1], &c[2], &c[3], &c[3])
        });
        let body2 = replace_all(&body2, regex!(r"(?m)^(\s*)store (?:volatile )?(\w+) ([^,]+), (\w+)( addrspace\(1\))?\* (%[\w.]+)(?:, align (\d+))?[^\n]*$"), |c| {
            let Some((scope, vol)) = of(&c[6], &derived) else { return c[0].to_string() };
            let Some(t) = suffix(&c[2]) else {
                fail.get_or_insert(format!("coherent: a store of {} in {entry}", &c[2]));
                return c[0].to_string();
            };
            let n = name(&scope, vol, &t);
            let d = format!("declare void @air.store.{n}({}, {} addrspace(1)*)", &c[2], &c[2]);
            if !declares.contains(&d) {
                declares.push(d);
            }
            let (cast, p) = ptr(&c[1], &c[2], c.get(5).map_or("", |m| m.as_str()), &c[6]);
            let align = c.get(7).map_or(String::new(), |a| format!(" align {}", a.as_str()));
            format!("{cast}{}tail call void @air.store.{n}({} {}, {} addrspace(1)* nonnull{align} {p})", &c[1], &c[2], &c[3], &c[2])
        });
        if let Some(e) = fail {
            return Err(e);
        }
        // anything else on such a pointer (an atomic, a memcpy, a call) isn't one we know
        for l in body2.lines() {
            let t = l.trim_start();
            if regex!(r"\btail call [^@]*@air\.(?:load|store)\.\w+_coherent|^%coherent\.\d+ = addrspacecast").is_match(t) {
                continue;
            }
            for x in &derived {
                // (whole values: `%i1` isn't `%i1.i`)
                if regex!(r"\b(?:load|store|call|atomicrmw|cmpxchg)\b").is_match(t) && regex!(r"%[\w.$]+").find_iter(t).any(|m| m.as_str() == x.0) && !regex!(r"^%[\w.]+ = (?:getelementptr|bitcast|addrspacecast|select|phi)\b").is_match(t) {
                    return Err(format!("coherent: `{}` in {entry}: an access to a coherent buffer ({}) we don't lower", t.trim(), x.0));
                }
            }
        }
        out = out.replacen(body, &body2, 1);
        // what this entry first declares follows it, as Xcode's declarations follow their first use
        let fresh: Vec<String> = declares.drain(placed..).collect();
        if !fresh.is_empty() {
            let at = out.find(&body2).map(|i| i + body2.len()).and_then(|i| out[i..].find("\n}\n").map(|e| i + e + 3)).unwrap_or(out.len());
            let block: String = fresh.iter().map(|d| format!("\n{d}\n")).collect();
            out.insert_str(at, &block);
            placed_all.extend(fresh);
        }
        declares = placed_all.clone();
        placed = declares.len();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_initializer_setting_predicates_is_neither_writeonly_nor_norecurse() {
        let ir = "; Function Attrs: nofree norecurse nounwind writeonly\ndefine internal void @_GLOBAL__sub_I_x() #0 section \"air.static_init\" {\n  store i8 1, i8 addrspace(2)* @__metal_implicit_fc_pred_0, align 1\n  ret void\n}\n\ndefine void @k() #0 {\n  ret void\n}\n\nattributes #0 = { nofree norecurse nounwind writeonly \"frame-pointer\"=\"all\" }\n";
        let out = predicate_init_attrs(ir);
        assert!(out.contains("; Function Attrs: nofree nounwind\ndefine internal void @_GLOBAL__sub_I_x() #1 section"), "{out}");
        assert!(out.contains("define void @k() #0 {") && out.contains("attributes #1 = { nofree nounwind \"frame-pointer\"=\"all\" }\n"), "{out}");
        // none set: as it was
        let none = ir.replace("@__metal_implicit_fc_pred_0", "@_ZL1a");
        assert_eq!(predicate_init_attrs(&none), none);
    }

    #[test]
    fn predicates_named_as_xcode_kept_by_compiler_used() {
        let ir = "@_ZL1a = internal addrspace(2) global i8 undef, align 1\n@_ZL14__msl_fcpred_0 = internal addrspace(2) global i8 0, align 1\n@_ZL14__msl_fcpred_1 = internal addrspace(2) global i8 0, align 1\n\ndefine internal void @__cxx_global_var_init() {\n  %c = call i8 @air.normalize_function_constant_predicate.i8(i8 1)\n  store i8 %c, i8 addrspace(2)* @_ZL14__msl_fcpred_0, align 1, !tbaa !3\n  ret void\n}\n";
        let out = fc_predicates(ir);
        assert!(!out.contains("__msl_fcpred"), "{out}");
        assert!(out.contains("store i8 %c, i8 addrspace(2)* @__metal_implicit_fc_pred_0, align 1\n"), "{out}");
        assert!(out.contains("@__metal_implicit_fc_pred_1 = internal addrspace(2) global i8 0, align 1\n@llvm.compiler.used = appending global [2 x i8*] [i8* addrspacecast (i8 addrspace(2)* @__metal_implicit_fc_pred_0 to i8*), i8* addrspacecast (i8 addrspace(2)* @__metal_implicit_fc_pred_1 to i8*)], section \"llvm.metadata\"\n"), "{out}");
        assert_eq!(fc_predicates("@x = global i8 0\n"), "@x = global i8 0\n");
    }

    #[test]
    fn the_predicate_intrinsic_is_declared_after_the_first_predicated_entry_point() {
        let ir = "define void @a() {\n  ret void\n}\n\ndefine void @b() {\n  ret void\n}\n\n; Function Attrs: nounwind\ndeclare i8 @air.normalize_function_constant_predicate.i8(i8) #1\n\ndefine internal void @_GLOBAL__sub_I_x() {\n  ret void\n}\n";
        let out = predicate_declaration(ir, &["b".to_string()]);
        let (b, d, g) = (out.find("@b()").unwrap(), out.find("declare i8 @air.normalize").unwrap(), out.find("@_GLOBAL__sub_I_x").unwrap());
        assert!(b < d && d < g, "{out}");
        assert!(out.contains("}\n\n; Function Attrs: nounwind\ndeclare i8 @air.normalize_function_constant_predicate.i8(i8) #1\n\ndefine internal"), "{out}");
        assert_eq!(predicate_declaration(ir, &[]), ir);
    }

    use super::*;

    #[test]
    fn a_parameter_every_call_passes_thread_memory_is_marked_thread() {
        let ir = r#"define void @k(i32 addrspace(1)* %d) {
  %s = alloca %S, align 8
  %p = getelementptr inbounds %S, %S* %s, i64 0, i32 1
  call void @next(%S* noundef nonnull %s, i32 2)
  call void @leaf(i32* noundef %p)
  %c = bitcast i32 addrspace(1)* %d to i32*
  call void @dev(i32* %c)
  call void @dev(i32* %p)
  call void @taken(i32* %p)
  store void (i32*)* @taken, void (i32*)** null
  ret void
}

define void @next(%S* noundef %this, i32 %n) {
  %t = bitcast %S* %this to i8*
  call void @next(%S* %this, i32 %n)
  ret void
}

define void @leaf(i32* noundef %q) {
  ret void
}

define void @dev(i32* %q) {
  ret void
}

define void @taken(i32* %q) {
  ret void
}
"#;
        let out = thread_pointer_params(ir, &["k".to_string()]);
        // an alloca, and a recursion passing its own
        assert!(out.contains("define void @next(%S* noundef \"air-thread\" %this, i32 %n)"), "{out}");
        // a GEP of an alloca
        assert!(out.contains("define void @leaf(i32* noundef \"air-thread\" %q)"), "{out}");
        // one call passes device memory (through a flat cast)
        assert!(out.contains("define void @dev(i32* %q)"), "{out}");
        // used otherwise than called
        assert!(out.contains("define void @taken(i32* %q)"), "{out}");
        // the entry's own, and the calls, are as they were
        assert!(out.contains("define void @k(i32 addrspace(1)* %d)"));
        assert_eq!(out.matches("air-thread").count(), 2);
    }

    #[test]
    fn entries_move_as_the_text_edits_did() {
        let ir = "; ModuleID\n\n; Function Attrs: a\ndefine void @u1() {\n  ret void\n}\n\ndeclare void @x()\n\n; Function Attrs: b\ndefine void @k1() {\n  ret void\n}\n\ndefine void @u2() {\n  ret void\n}\n\n\ndefine void @k2() {\n  ret void\n}\ndefine void @u3() {\n  ret void\n}\n\ndefine void @k3() {\n  ret void\n}\n\nattributes #0 = { }\n";
        let mut home = std::collections::HashMap::new();
        for (u, k) in [("u1", "k1"), ("u2", "k2"), ("u3", "k1"), ("k1", "k1"), ("u3x", "k3")] {
            home.insert(u.to_string(), k.to_string());
        }
        assert_eq!(entries_at_stages(ir, &home), entries_at_stages_by_text(ir, &home));
        home.insert("k2".into(), "k2".into());
        home.insert("u1".into(), "k2".into());
        assert_eq!(entries_at_stages(ir, &home), entries_at_stages_by_text(ir, &home));
    }

    #[test]
    fn a_coherent_buffers_loads_and_stores_are_airs() {
        let ir = "define void @k(i32 addrspace(1)* noundef %p, i32 addrspace(2)* %v, i32 %i) {\n  %a = getelementptr inbounds i32, i32 addrspace(1)* %p, i64 1\n  %x = load volatile i32, i32 addrspace(1)* %a, align 4, !tbaa !3\n  %y = load i32, i32 addrspace(2)* %v, align 4\n  store volatile i32 %y, i32 addrspace(1)* %p, align 4, !tbaa !3\n  ret void\n}\n";
        let out = coherent_accesses(ir, &[("k".into(), 0, "system".into(), true)]).unwrap();
        assert!(out.contains("%x = tail call i32 @air.load.system_coherent.volatile.i32.p1i32(i32 addrspace(1)* nonnull align 4 %a)"), "{out}");
        assert!(out.contains("tail call void @air.store.system_coherent.volatile.i32.p1i32(i32 %y, i32 addrspace(1)* nonnull align 4 %p)"), "{out}");
        assert!(out.contains("%y = load i32, i32 addrspace(2)* %v"), "{out}");
        assert!(out.contains("declare i32 @air.load.system_coherent.volatile.i32.p1i32(i32 addrspace(1)*)"), "{out}");
        // an access we don't lower fails
        let bad = "define void @k(i32 addrspace(1)* %p) {\n  %r = atomicrmw add i32 addrspace(1)* %p, i32 1 seq_cst\n  ret void\n}\n";
        assert!(coherent_accesses(bad, &[("k".into(), 0, "device".into(), false)]).is_err());
    }

    #[test]
    fn only_the_frontends_layers_inline_first() {
        let ir = "define internal void @_ZL1kv() alwaysinline #0 {\nentry:\n  ret void\n}\ndefine linkonce_odr void @_ZNK5metal7__vpartIDv4_fLi0EfLi4EE3putEf() #0 {\nentry:\n  ret void\n}\ndefine linkonce_odr void @_ZN5metal5fractEf() #0 comdat {\nentry:\n  ret void\n}\ndefine linkonce_odr void @_ZNK5metal9texture2dIfE5widthEv() #0 comdat align 2 {\nentry:\n  ret void\n}\ndefine internal void @_ZL1hv() alwaysinline #1 {\nentry:\n  ret void\n}\nattributes #0 = { alwaysinline nounwind }\nattributes #1 = { nounwind }\n";
        let out = only_frontend_inlines(ir, &["_ZL1kv".to_string()].into());
        assert!(out.contains("@_ZL1kv() alwaysinline #0 {"));
        assert!(out.contains("3putEf() #0 {"));
        assert!(out.contains("5fractEf() #2 comdat {"));
        assert!(out.contains("5widthEv() #2 comdat align 2 {"));
        assert!(out.contains("@_ZL1hv() \"msl.ai\" #1 {"));
        assert!(out.contains("attributes #2 = { \"msl.ai\" nounwind }"));
        assert_eq!(restore_always_inline(&out).matches("alwaysinline").count(), 4);
    }

    #[test]
    fn xcode_scopes_follow_each_access_to_its_parameters() {
        let ir = "define void @k(float addrspace(1)* noalias %a, %struct._texture_2d_t addrspace(1)* noalias %t, float addrspace(2)* noalias %c, i32 %i) #0 {\nentry:\n  %p = getelementptr inbounds float, float addrspace(2)* %c, i64 1\n  %v = load float, float addrspace(2)* %p, align 4, !tbaa !1\n  %w = tail call i32 @air.get_width_texture_2d(%struct._texture_2d_t addrspace(1)* nocapture readonly %t, i32 0) #1\n  %g = load float, float addrspace(2)* @g, align 4\n  store float %v, float addrspace(1)* %a, align 4\n  ret void\n}\ndeclare i32 @air.get_width_texture_2d(%struct._texture_2d_t addrspace(1)* nocapture readonly, i32) argmemonly nounwind readonly\nattributes #0 = { nounwind }\nattributes #1 = { argmemonly nounwind readonly }\n!1 = !{!\"x\"}\n";
        let out = xcode_alias_scopes(ir, &["k".to_string()]);
        assert!(out.contains("define void @k(float addrspace(1)* %a, %struct._texture_2d_t addrspace(1)* %t, float addrspace(2)* %c, i32 %i) #0 {"));
        assert!(out.contains("!2 = distinct !{!2, !\"air-alias-scopes(k)\"}"));
        assert!(out.contains("!3 = distinct !{!3, !2, !\"air-alias-scope-arg(0)\"}"));
        assert!(out.contains("!4 = distinct !{!4, !2, !\"air-alias-scope-textures\"}"));
        assert!(out.contains("!5 = distinct !{!5, !2, !\"air-alias-scope-arg(2)\"}"));
        // the constant buffer's load: its own scope, the others' noalias
        assert!(out.contains("%v = load float, float addrspace(2)* %p, align 4, !tbaa !1, !alias.scope !6, !noalias !7"));
        assert!(out.contains("!6 = !{!5}") && out.contains("!7 = !{!3, !4}"));
        assert!(out.contains("i32 0) #1, !alias.scope !8, !noalias !9"));
        // a global: before O2 the placeholder only (after it, nothing)
        assert!(out.contains("%g = load float, float addrspace(2)* @g, align 4, !alias.scope !14\n") && out.contains("!14 = !{!13}"), "{out}");
        assert!(out.contains("store float %v, float addrspace(1)* %a, align 4, !alias.scope !10, !noalias !11"));
    }

    #[test]
    fn a_loops_pointer_has_its_parameters_scope() {
        // `x += 4` in a loop: the pointer's phi takes its latch value from itself
        let ir = "define void @k(float addrspace(1)* %x, float addrspace(1)* %y, i32 %n) #0 {\nentry:\n  br label %loop\n\nloop:\n  %p = phi float addrspace(1)* [ %x, %entry ], [ %q, %loop ]\n  %i = phi i32 [ 0, %entry ], [ %j, %loop ]\n  %v = load float, float addrspace(1)* %p, align 4\n  store float %v, float addrspace(1)* %y, align 4\n  %q = getelementptr inbounds float, float addrspace(1)* %p, i64 4\n  %j = add i32 %i, 1\n  %c = icmp slt i32 %j, %n\n  br i1 %c, label %loop, label %exit\n\nexit:\n  ret void\n}\nattributes #0 = { nounwind }\n";
        let out = xcode_alias_scopes(ir, &["k".to_string()]);
        assert!(regex::Regex::new(r"%v = load float, float addrspace\(1\)\* %p, align 4, !alias.scope !\d+, !noalias !\d+").unwrap().is_match(&out), "{out}");
    }

    #[test]
    fn calls_inlined_from_elsewhere_are_nounwind() {
        let ir = "define float @_Z1gf(float %x) #0 {\n  %y = call float @_Z1hf(float %x) #1\n  ret float %y\n}\ndefine float @_Z1hf(float %x) #0 {\n  ret float %x\n}\ndefine float @_ZL1kf(float %x) #0 {\n  %y = call float @_Z1gf(float %x) #1\n  ret float %y\n}\nattributes #0 = { nounwind }\nattributes #1 = { convergent nobuiltin \"no-builtins\" }\n";
        let home: std::collections::HashMap<String, String> = [("_ZL1kf".to_string(), "k".to_string())].into_iter().collect();
        let tagged = tag_user_calls(ir, &home);
        assert!(tagged.contains("call float @_Z1hf(float %x) #1, !msl.home !{!\"_Z1gf\"}"));
        assert!(tagged.contains("call float @_Z1gf(float %x) #1, !msl.home !{!\"k\"}"));
        // after O2: g inlined into the entry point k, its call to h with it; k's own call stays as written
        let after = "define float @k(float %x) #0 {\n  %y = call float @_Z1hf(float %x) #1, !msl.home !5\n  %z = call float @_Z1gf(float %x) #1, !msl.home !6\n  ret float %y\n}\nattributes #0 = { nounwind }\nattributes #1 = { convergent nobuiltin \"no-builtins\" }\n!5 = !{!\"_Z1gf\"}\n!6 = !{!\"k\"}\n";
        let out = nounwind_inlined_calls(after);
        assert!(out.contains("%y = call float @_Z1hf(float %x) #2\n"));
        assert!(out.contains("%z = call float @_Z1gf(float %x) #1\n"));
        assert!(out.contains("attributes #2 = { convergent nobuiltin nounwind \"no-builtins\" }"));
        assert!(!out.contains("msl.home") && !out.contains("!5 ="));
        // other single-string nodes stay
        assert!(nounwind_inlined_calls(&format!("{after}!7 = !{{!\"Simple C++ TBAA\"}}\n")).contains("!7 = !{!\"Simple C++ TBAA\"}"));
    }

    #[test]
    fn bools_convert_as_xcode_converts_them() {
        let ir = "define spir_func float @_Z1fbf(i1 %b, float %x) {\n  %conv = uitofp i1 %b to float\n  %tobool = fcmp une float %x, 0.000000e+00\n  %cmp = fcmp une float %x, 0.000000e+00\n  ret float %conv\n}\n";
        let out = user_scalar_conversions(ir);
        assert!(out.contains("%conv = tail call fast float @air.convert.f.f32.u.i1(i1 %b)"));
        assert!(out.contains("%tobool = tail call i1 @air.convert.u.i1.f.f32(float %x)"));
        // a comparison the user wrote stays one
        assert!(out.contains("%cmp = fcmp une float %x, 0.000000e+00"));
    }

    #[test]
    fn a_half_taken_as_a_bool_converts_as_a_float_unless_negated() {
        let ir = "define spir_func i1 @_Z1fDF16_(half %x, half %y, bfloat %z) {\n  %tobool = fcmp fast une half %x, 0xH0000\n  %tobool1 = fcmp fast une half %y, 0xH0000\n  %lnot = xor i1 %tobool1, true\n  %tobool2 = fcmp fast une bfloat %z, 0xR0000\n  %tobool3 = fcmp fast une half %y, 0xH0000\n  br i1 %tobool3, label %if.end, label %if.then\nif.then:\n  br label %if.end\nif.end:\n  ret i1 %tobool\n}\n";
        let out = user_scalar_conversions(ir);
        assert!(out.contains("  %tobool.ext = fpext half %x to float\n  %tobool = tail call i1 @air.convert.u.i1.f.f32(float %tobool.ext)\n"), "{out}");
        assert!(out.contains("  %tobool1 = tail call i1 @air.convert.u.i1.f.f16(half %y)\n"), "{out}");
        assert!(out.contains("  %tobool2 = tail call i1 @air.convert.u.i1.f.bf16(bfloat %z)\n"), "{out}");
        assert!(out.contains("  %tobool3 = tail call i1 @air.convert.u.i1.f.f16(half %y)\n"), "{out}");
        assert!(out.contains("declare i1 @air.convert.u.i1.f.f32(float)") && out.contains("declare i1 @air.convert.u.i1.f.f16(half)"), "{out}");
    }

    #[test]
    fn moved_values_are_frozen() {
        let ir = "define float @f(float %x, i16 %l) {\n  %a = call spir_func noundef float @air.simd_shuffle.f32(float noundef %x, i16 noundef zeroext %l) #3\n  %b = call spir_func noundef float @air.simd_sum.f32(float noundef %a) #3\n  ret float %b\n}\n";
        let out = freeze_moved_values(ir);
        assert!(out.contains("  %__fz1 = freeze float %x\n  %a = call spir_func noundef float @air.simd_shuffle.f32(float noundef %__fz1, i16 noundef zeroext %l) #3\n"));
        assert!(out.contains("@air.simd_sum.f32(float noundef %a)"));
        assert!(!out.contains("%__fz2"));
    }

    #[test]
    fn helper_type_clashes_do_not_number_user_types() {
        let ir = "%\"struct.metal::matrix\" = type { [3 x <3 x float>] }\n%\"struct.metal::__vbuild\" = type { <2 x float>, i32 }\n%\"struct.metal::__vbuild.0\" = type { <4 x float>, i32 }\n%struct.S.1 = type { i32 }\n%\"struct.metal::texture2d.3\" = type { %struct._texture_2d_t addrspace(1)* }\n%\"struct.metal::matrix.4\" = type { [4 x <2 x float>] }\n%\"struct.metal::matrix.2\" = type { [4 x <4 x float>] }\n%struct.S = type { float }\ndefine void @f(%\"struct.metal::matrix.2\"* %m, %struct.S.1* %s) {\n  ret void\n}\n";
        let out = renumber_types(ir);
        assert!(out.contains("%\"struct.metal::matrix.1\" = type { [4 x <4 x float>] }"));
        assert!(out.contains("define void @f(%\"struct.metal::matrix.1\"* %m, %struct.S.0* %s)"));
        assert!(out.contains("%struct.S = type { float }"));
        assert!(out.contains("%\"struct.metal::__vbuild.0\" = type"));
        assert!(out.contains("%\"struct.metal::texture2d.3\" = type"));
        assert!(out.contains("%\"struct.metal::matrix.2\" = type { [4 x <2 x float>] }"));
        // inside an array type
        let ir = "%\"struct.metal::__vbuild.0\" = type { i32 }\n%\"struct.metal::sgm.1\" = type { <64 x half> }\n  %mq = alloca [2 x %\"struct.metal::sgm.1\"], align 128\n";
        assert!(renumber_types(ir).contains("alloca [2 x %\"struct.metal::sgm.0\"], align 128"), "{}", renumber_types(ir));
    }

    #[test]
    fn conversions_become_air_convert() {
        let ir = "define void @f(i32 %a, <2 x half> %h, float %s) {\n  %x = sitofp i32 %a to float\n  %y = fpext <2 x half> %h to <2 x float>\n  %z = fpext float %s to double\n  ret void\n}\n";
        let out = air_conversions(ir);
        assert!(out.contains("%x = tail call fast float @air.convert.f.f32.s.i32(i32 %a)"));
        assert!(out.contains("%y = tail call fast <2 x float> @air.convert.f.v2f32.f.v2f16(<2 x half> %h)"));
        assert!(out.contains("%z = fpext float %s to double"));
        // scalars declared first
        assert!(out.find("declare float @air.convert.f.f32.s.i32").unwrap() < out.find("declare <2 x float>").unwrap());
    }

    #[test]
    fn struct_type_vector_fields_read_through_the_struct_get_element_types() {
        let ir = "!3 = !{!\"omnipotent char\", !4, i64 0}\n!4 = !{!\"Simple C++ TBAA\"}\n!5 = !{!3, !3, i64 0}\n!6 = !{!\"float\", !3, i64 0}\n!7 = !{!\"_ZTS1S\", !6, i64 0, !3, i64 16}\n!8 = !{!\"_ZTS1T\", !3, i64 0}\n";
        // S { float a; float4 b; } has a vector at 16; T { char c; } has none
        let structs = [vec![(0, 4, None), (16, 16, Some("float".into()))]];
        // b read only as a whole vector (or not at all): it stays char, as Xcode's GPUImage3 uniforms
        let out = vector_tbaa(ir, &structs);
        assert!(out.contains("!7 = !{!\"_ZTS1S\", !6, i64 0, !3, i64 16}"), "{out}");
        assert!(out.contains("!8 = !{!\"_ZTS1T\", !3, i64 0}"));
        // an element of b read through S (`s.b.y`): its element's type
        let read = format!("{ir}!9 = !{{!7, !6, i64 20}}\n");
        let out = vector_tbaa(&read, &structs);
        assert!(out.contains("!7 = !{!\"_ZTS1S\", !6, i64 0, !6, i64 16}"), "{out}");
    }

    #[test]
    fn scopes_o2_dropped_stay_dropped() {
        let ir = "define void @k(float addrspace(1)* %a, float addrspace(1)* %b) {\n  %x = load float, float addrspace(1)* %a, align 4\n  %y = load float, float addrspace(1)* %b, align 4\n  call void @h(float addrspace(1)* %a)\n  ret void\n}\ndefine void @h(float addrspace(1)* %p) {\n  %z = load float, float addrspace(1)* %p, align 4\n  ret void\n}\n";
        let entries = ["k".to_string()];
        let pre = xcode_alias_scopes(ir, &entries);
        // the entry's accesses are scoped, its call has the placeholder, the helper has none
        assert!(pre.contains("%x = load float, float addrspace(1)* %a, align 4, !alias.scope"), "{pre}");
        assert!(regex!(r"call void @h\(float addrspace\(1\)\* %a\), !alias\.scope !\d+").is_match(&pre), "{pre}");
        assert!(pre.contains("%z = load float, float addrspace(1)* %p, align 4\n"), "{pre}");
        // after O2: %y lost its scope (a hoist), %x kept one, the helper's goes
        let post_in = regex!(r"(%y = load float, float addrspace\(1\)\* %b, align 4), !alias\.scope !\d+(, !noalias !\d+)?").replace(&pre, "$1").to_string();
        let post = xcode_alias_scopes_kept(&post_in, &entries);
        assert!(post.contains("%y = load float, float addrspace(1)* %b, align 4\n"), "{post}");
        assert!(regex!(r"%x = load float, float addrspace\(1\)\* %a, align 4, !alias\.scope !\d+, !noalias !\d+").is_match(&post), "{post}");
        assert!(!post.contains("msl-pending") || !regex!(r"(?m)^\s+.*!alias\.scope !\d+").find_iter(&post).any(|m| m.as_str().contains("@h(")), "{post}");
    }

    #[test]
    fn a_parameter_o2_stopped_using_keeps_its_scope() {
        // the store's !noalias list's length
        let store_noalias = |ir: &str| -> usize {
            let c = regex!(r"store i8 %x, i8 addrspace\(1\)\* %c, align 1, !alias\.scope !\d+, !noalias (!\d+)").captures(ir).expect(ir);
            Regex::new(&format!(r"(?m)^{} = !\{{(.*)\}}$", &c[1])).unwrap().captures(ir).unwrap()[1].split(", ").count()
        };
        let ir = "define void @k(i8 addrspace(1)* %a, i8 addrspace(1)* %b, i8 addrspace(1)* %c) {\n  %x = load i8, i8 addrspace(1)* %a, align 1\n  %y = load i8, i8 addrspace(1)* %b, align 1\n  %d = udiv i8 %x, %y\n  store i8 %x, i8 addrspace(1)* %c, align 1\n  ret void\n}\n";
        let entries = ["k".to_string()];
        let pre = xcode_alias_scopes(ir, &entries);
        // after O2: %y is gone (`a / b` on bools is `a`), so %b has no use left; the store's !noalias
        // still names a's and b's scopes, as Xcode's (made before its O2) do
        let post = xcode_alias_scopes_kept(&regex!(r"(?m)^  %(?:y = load|d = udiv) .*\n").replace_all(&pre, ""), &entries);
        assert_eq!(store_noalias(&post), 2, "{post}");
        assert!(!post.contains("msl-scoped") && !post.contains("msl.scoped"), "{post}");
        // a parameter passed to a function that loads through it keeps its scope (MLX's reduce helpers,
        // inlined by O2); one passed to a function that never uses it gets none (an mxfp kernel's `biases`)
        for (h, keeps) in [("define void @h(i8 addrspace(1)* %p) {\n  %z = load i8, i8 addrspace(1)* %p, align 1\n  ret void\n}\n", 2), ("define void @h(i8 addrspace(1)* %p) {\n  ret void\n}\n", 1)] {
            let ir2 = format!("define void @k(i8 addrspace(1)* %a, i8 addrspace(1)* %b, i8 addrspace(1)* %c) {{\n  %x = load i8, i8 addrspace(1)* %a, align 1\n  call void @h(i8 addrspace(1)* %b)\n  store i8 %x, i8 addrspace(1)* %c, align 1\n  ret void\n}}\n{h}");
            let pre2 = xcode_alias_scopes(&ir2, &entries);
            assert_eq!(store_noalias(&xcode_alias_scopes_kept(&regex!(r"(?m)^  call void @h.*\n").replace(&pre2, ""), &entries)), keeps, "{h}");
        }
    }

    #[test]
    fn function_constants_each_with_its_initializer() {
        let ir = "@_ZL7has_opt = internal addrspace(2) global i8 0, align 1\n@__msl_fcinit_8_c_opt = linkonce_odr hidden addrspace(2) externally_initialized constant i8 undef, align 1\n@_ZL1a = internal addrspace(2) global i32 undef, align 4\n@_ZL5c_opt = internal addrspace(2) global i8 undef, align 1\n@__msl_fcinit_0_a = linkonce_odr hidden addrspace(2) externally_initialized constant i32 undef, align 4\n\ndefine internal void @__cxx_global_var_init() {\n  %d = call i1 @air.is_function_constant_defined(i8 addrspace(2)* @__msl_fcinit_8_c_opt)\n  store i8 0, i8* @_ZL7has_opt, align 1\n  ret void\n}\n\ndeclare i1 @air.is_function_constant_defined(i8 addrspace(2)*)\n\ndefine void @k() {\n  ret void\n}\n\ndefine internal void @_GLOBAL__sub_I_x() {\n  call void @__cxx_global_var_init()\n  ret void\n}\n";
        let out = order_constants(ir, &["a".to_string(), "c_opt".to_string()]);
        assert!(out.starts_with("@_ZL1a = internal addrspace(2) global i32 undef, align 4\n@__msl_fcinit_0_a = linkonce_odr hidden addrspace(2) externally_initialized constant i32 undef, align 4\n@_ZL5c_opt = internal addrspace(2) global i8 undef, align 1\n@__msl_fcinit_8_c_opt = linkonce_odr hidden addrspace(2) externally_initialized constant i8 undef, align 1\n@_ZL7has_opt = internal addrspace(2) global i8 0, align 1\n"), "{out}");
        let (k, init, decl, ctor) = (out.find("@k(").unwrap(), out.find("@__cxx_global_var_init() {").unwrap(), out.find("declare i1 @air.is_function_constant_defined").unwrap(), out.find("@_GLOBAL__sub_I_x").unwrap());
        assert!(k < init && init < decl && decl < ctor, "{out}");
    }

    #[test]
    fn an_entry_point_stands_where_its_stage_function_does() {
        let ir = "define void @a() {\n  ret void\n}\n\n; Function Attrs: x\ndefine internal void @s() {\n  call void @llvm.lifetime.start.p0i8(i64 4, i8* null)\n  ret void\n}\n\ndeclare void @llvm.lifetime.start.p0i8(i64, i8*)\n\n; Function Attrs: y\ndefine void @e() {\n  call void @s()\n  ret void\n}\n";
        let home = [("s".to_string(), "e".to_string())].into_iter().collect();
        let out = entries_at_stages(ir, &home);
        assert_eq!(out, "define void @a() {\n  ret void\n}\n\n; Function Attrs: y\ndefine void @e() {\n  call void @s()\n  ret void\n}\n\n; Function Attrs: x\ndefine internal void @s() {\n  call void @llvm.lifetime.start.p0i8(i64 4, i8* null)\n  ret void\n}\n\ndeclare void @llvm.lifetime.start.p0i8(i64, i8*)\n\n");
    }

    #[test]
    fn a_vector_comparison_is_a_bool_vector() {
        let ir = "define void @f(<4 x float> %a, <4 x float> %b, <4 x i1> %m) {\n  %c = fcmp olt <4 x float> %a, %b\n  %s = sext <4 x i1> %c to <4 x i32>\n  %t = sext <4 x i1> %m to <4 x i32>\n  ret void\n}\n";
        let out = vector_compares_as_bools(ir);
        assert!(out.contains("%s = zext <4 x i1> %c to <4 x i32>"), "{out}");
        assert!(out.contains("%t = sext <4 x i1> %m to <4 x i32>"), "{out}");
    }

    #[test]
    fn a_memmove_between_spaces_is_a_memcpy() {
        let ir = "define void @k(i8 addrspace(3)* %t, i8 addrspace(1)* %x, i8 addrspace(1)* %y) {\n  call void @llvm.memmove.p3i8.p1i8.i64(i8 addrspace(3)* align 4 %t, i8 addrspace(1)* align 4 %x, i64 16, i1 false)\n  call void @llvm.memmove.p1i8.p1i8.i64(i8 addrspace(1)* align 4 %y, i8 addrspace(1)* align 4 %x, i64 16, i1 false)\n  ret void\n}\n\n; Function Attrs: argmemonly nocallback nofree nounwind willreturn\ndeclare void @llvm.memmove.p3i8.p1i8.i64(i8 addrspace(3)* nocapture writeonly, i8 addrspace(1)* nocapture readonly, i64, i1 immarg) #1\n";
        let out = disjoint_memmoves(ir);
        assert!(out.contains("  call void @llvm.memcpy.p3i8.p1i8.i64(i8 addrspace(3)* align 4 %t"), "{out}");
        assert!(out.contains("  call void @llvm.memmove.p1i8.p1i8.i64("), "{out}");
        assert!(out.contains("declare void @llvm.memcpy.p3i8.p1i8.i64(i8 addrspace(3)* noalias nocapture writeonly, i8 addrspace(1)* noalias nocapture readonly, i64, i1 immarg) #1\n"), "{out}");
    }

    #[test]
    fn this_is_noundef_alone() {
        let ir = "define linkonce_odr float @_ZN1AclEf(%struct.A* noundef nonnull align 1 dereferenceable(1) %this, float noundef %x) #1 align 2 {\n  ret float %x\n}\ndefine void @k(%struct.A* %a, float* noundef nonnull align 4 dereferenceable(4) %p) {\n  %y = call noundef float @_ZN1AclEf(%struct.A* noundef nonnull align 1 dereferenceable(1) %a, float noundef 1.0) #2\n  %z = call float @f(float* noundef nonnull align 4 dereferenceable(4) %p)\n  ret void\n}\n";
        let out = this_attrs(ir);
        assert!(out.contains("@_ZN1AclEf(%struct.A* noundef %this, float noundef %x) #1 align 2 {"), "{out}");
        assert!(out.contains("call noundef float @_ZN1AclEf(%struct.A* noundef %a, float noundef 1.0) #2"), "{out}");
        assert!(out.contains("@f(float* noundef nonnull align 4 dereferenceable(4) %p)"), "{out}");
        assert!(out.contains("define void @k(%struct.A* %a, float* noundef nonnull align 4 dereferenceable(4) %p)"), "{out}");
    }

    #[test]
    fn threadgroup_variables_only_in_stages() {
        let ir = "@_ZZL1kPfE6shared = internal addrspace(3) global [16 x float] undef, align 4\n@_ZZ5pairsIfEvPKT_E1t = linkonce_odr dso_local global [32 x %struct.Pair] zeroinitializer, section \"msl.threadgroup\", comdat, align 4\ndefine internal void @_ZL1kPf(float* %p) {\n  ret void\n}\ndefine linkonce_odr void @_Z5pairsIfEvPKT_(float* %x) {\n  ret void\n}\n";
        assert!(threadgroup_outside_stages(ir, &["_ZL1kPf".into(), "_Z5pairsIfEvPKT_".into()]).is_ok());
        let e = threadgroup_outside_stages(ir, &["_ZL1kPf".into()]).unwrap_err();
        assert!(e.contains("cannot be declared in a non-qualified function: `t` in _Z5pairsIfEvPKT_"), "{e}");
    }

    #[test]
    fn shift_amounts_are_masked_to_the_width() {
        let ir = "define void @f(i32 %a, i32 %b, i64 %c, i64 %d, <2 x i32> %v, <2 x i32> %w) {\n  %shl = shl i32 %a, %b\n  %shr = ashr i64 %c, %d\n  %shr3 = lshr <2 x i32> %v, %w\n  %shl4 = shl i32 %a, 33\n  %shr5 = lshr <2 x i32> %v, <i32 1, i32 35>\n  %bf.shl = shl i32 %a, %b\n  ret void\n}\n";
        let out = shift_masks(ir);
        assert!(out.contains("  %shl.mask = and i32 %b, 31\n  %shl = shl i32 %a, %shl.mask\n"), "{out}");
        assert!(out.contains("  %shr.mask = and i64 %d, 63\n  %shr = ashr i64 %c, %shr.mask\n"), "{out}");
        assert!(out.contains("  %shr3.mask = and <2 x i32> %w, <i32 31, i32 31>\n  %shr3 = lshr <2 x i32> %v, %shr3.mask\n"), "{out}");
        assert!(out.contains("  %shl4 = shl i32 %a, 1\n"), "{out}");
        assert!(out.contains("  %shr5 = lshr <2 x i32> %v, <i32 1, i32 3>\n"), "{out}");
        assert!(out.contains("  %bf.shl = shl i32 %a, %b\n"), "{out}");
    }

    #[test]
    fn small_constant_structs_are_stored_field_by_field() {
        let ir = "%struct.P = type { i32, bfloat }\n%struct.Q = type { %struct.P, [2 x i8] }\n@__const.f.p = private unnamed_addr constant %struct.P { i32 0, bfloat 0xR7F80 }, align 4\n@__const.g.q = private unnamed_addr constant %struct.Q { %struct.P zeroinitializer, [2 x i8] c\"\\01\\02\" }, align 4\n@__const.h.q = private unnamed_addr constant %struct.Q { %struct.P { i32 3, bfloat 0xR0000 }, [2 x i8] [i8 1, i8 2] }, align 4\ndefine void @f() {\n  %p = alloca %struct.P, align 4\n  %0 = bitcast %struct.P* %p to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 4 %0, i8* align 4 bitcast (%struct.P* @__const.f.p to i8*), i64 8, i1 false)\n  ret void\n}\ndefine void @g() {\n  %q = alloca %struct.Q, align 4\n  %0 = bitcast %struct.Q* %q to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 4 %0, i8* align 4 bitcast (%struct.Q* @__const.g.q to i8*), i64 12, i1 false)\n  ret void\n}\ndefine void @h() {\n  %q = alloca %struct.Q, align 4\n  %0 = bitcast %struct.Q* %q to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 4 %0, i8* align 4 bitcast (%struct.Q* @__const.h.q to i8*), i64 12, i1 false)\n  ret void\n}\n";
        let out = constant_inits(ir);
        assert!(out.contains("  %__ci1.0 = getelementptr inbounds %struct.P, %struct.P* %p, i32 0, i32 0\n  store i32 0, i32* %__ci1.0, align 4\n  %__ci1.1 = getelementptr inbounds %struct.P, %struct.P* %p, i32 0, i32 1\n  store bfloat 0xR7F80, bfloat* %__ci1.1, align 4\n"), "{out}");
        // (a string initialiser isn't one of its shapes: the copy stays)
        assert!(out.contains("bitcast (%struct.Q* @__const.g.q to i8*)"), "{out}");
        assert!(out.contains("  %__ci3.0.1 = getelementptr inbounds %struct.P, %struct.P* %__ci3.0, i32 0, i32 1\n  store bfloat 0xR0000, bfloat* %__ci3.0.1, align 4\n  %__ci3.1 = getelementptr inbounds %struct.Q, %struct.Q* %q, i32 0, i32 1\n  %__ci3.1.0 = getelementptr inbounds [2 x i8], [2 x i8]* %__ci3.1, i64 0, i64 0\n  store i8 1, i8* %__ci3.1.0, align 4\n  %__ci3.1.1 = getelementptr inbounds [2 x i8], [2 x i8]* %__ci3.1, i64 0, i64 1\n  store i8 2, i8* %__ci3.1.1, align 1\n"), "{out}");
    }

    #[test]
    fn constant_locals_are_initialised_in_place() {
        let ir = "@__const.f.m = private unnamed_addr constant %M { [4 x <2 x float>] [<2 x float> <float 0.000000e+00, float 1.000000e+00>, <2 x float> <float 1.000000e+00, float 1.000000e+00>, <2 x float> zeroinitializer, <2 x float> <float 1.000000e+00, float 0.000000e+00>] }, align 8\n@__const.g.w = private unnamed_addr constant [12 x float] [float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 3.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00, float 0.000000e+00], align 4\ndefine void @f() {\n  %m = alloca %M, align 8\n  %0 = bitcast %M* %m to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 8 %0, i8* align 8 bitcast (%M* @__const.f.m to i8*), i64 32, i1 false)\n  ret void\n}\ndefine void @g() {\n  %w = alloca [12 x float], align 4\n  %0 = bitcast [12 x float]* %w to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 4 %0, i8* align 4 bitcast ([12 x float]* @__const.g.w to i8*), i64 48, i1 false)\n  ret void\n}\n";
        let out = constant_inits(ir);
        assert!(!out.contains("call void @llvm.memcpy"), "{out}");
        assert!(out.contains("  %__ci1.f = getelementptr inbounds %M, %M* %m, i32 0, i32 0\n  %__ci1.b = bitcast [4 x <2 x float>]* %__ci1.f to <2 x float>*\n  %__ci1.e0 = getelementptr <2 x float>, <2 x float>* %__ci1.b, i64 0\n  store <2 x float> <float 0.000000e+00, float 1.000000e+00>, <2 x float>* %__ci1.e0, align 8\n"), "{out}");
        assert!(out.contains("store <2 x float> zeroinitializer, <2 x float>* %__ci1.e2, align 8"), "{out}");
        assert!(out.contains("  call void @llvm.memset.p0i8.i64(i8* align 4 %0, i8 0, i64 48, i1 false)\n  %__ci2.e5 = getelementptr inbounds [12 x float], [12 x float]* %w, i32 0, i32 5\n  store float 3.000000e+00, float* %__ci2.e5, align 4\n"), "{out}");
    }

    #[test]
    fn handles_are_tbaa_types_of_their_own() {
        let ir = "%\"struct.metal::sampler\" = type { %struct._sampler_t addrspace(2)* }\ndefine void @f(%\"struct.metal::sampler\"* %a, %\"struct.metal::sampler\"* %b) {\n  %x = bitcast %\"struct.metal::sampler\"* %a to i8*\n  %y = bitcast %\"struct.metal::sampler\"* %b to i8*\n  call void @llvm.memcpy.p0i8.p0i8.i64(i8* align 8 %x, i8* align 8 %y, i64 8, i1 false), !tbaa.struct !9\n  ret void\n}\n!3 = !{!4, !4, i64 0}\n!4 = !{!\"any pointer\", !5, i64 0}\n!5 = !{!\"omnipotent char\", !6, i64 0}\n!6 = !{!\"Simple C++ TBAA\"}\n!9 = !{i64 0, i64 8, !3}\n!13 = !{!\"_ZTSN5metal7samplerE\", !4, i64 0}\n!21 = !{!13, !4, i64 0}\n";
        let out = handle_tbaa(ir);
        assert!(out.contains("!22 = !{!\"__metal_sampler_t\", !5, i64 0}\n!23 = !{!22, !22, i64 0}"), "{out}");
        assert!(out.contains("!13 = !{!\"_ZTSN5metal7samplerE\", !22, i64 0}"), "{out}");
        assert!(out.contains("!21 = !{!13, !22, i64 0}"), "{out}");
        assert!(out.contains("i64 8, i1 false), !tbaa.struct !24") && out.contains("!24 = !{i64 0, i64 8, !23}"), "{out}");
    }

    #[test]
    fn a_template_instances_pointer_fields_get_their_spaces_by_layout() {
        let ir = "%struct.Loader = type <{ i32, [4 x i8], float*, i8* }>\n%struct.Other = type { float* }\ndefine void @f(%struct.Loader* %a, float* %v) {\n  %d = getelementptr inbounds %struct.Loader, %struct.Loader* %a, i32 0, i32 2\n  store float* %v, float** %d, align 8\n  %p = load float*, float** %d, align 8\n  ret void\n}\n";
        let layout = |fields: Vec<(u32, &str)>, size| crate::types::Layout { size, align: 8, fields: fields.into_iter().map(|(o, t)| (o, t.to_string(), "x".to_string())).collect() };
        let layouts = [
            ("Loader<float>".to_string(), layout(vec![(0, "int"), (8, "__attribute__((address_space(3))) float *"), (16, "const __attribute__((address_space(1))) uchar *")], 24)),
            ("Loader<half>".to_string(), layout(vec![(0, "int"), (8, "__attribute__((address_space(3))) half *"), (16, "const __attribute__((address_space(1))) uchar *")], 24)),
            // disagreeing instances leave a type flat
            ("Other<int>".to_string(), layout(vec![(0, "__attribute__((address_space(1))) int *")], 8)),
            ("Other<char>".to_string(), layout(vec![(0, "__attribute__((address_space(3))) char *")], 8)),
        ].into_iter().collect();
        let out = field_address_spaces(ir, &Default::default(), &layouts);
        // codegen's flat layouts take the spaces the template declares
        let field = |name: &str, ty: &str| crate::ast::Param { name: name.into(), ty: ty.into(), desugared: ty.into(), attrs: vec![], stage_in: false, coherent: None, count: None, tparam: false };
        let named = crate::types::Layout { size: 24, align: 8, fields: vec![(0, "int".into(), "n".into()), (8, "float *".into(), "dst".into()), (16, "const uchar *".into(), "src".into())] };
        let flat = [("Loader<float>".to_string(), named)].into_iter().collect();
        // (src's type names no space: it stays flat)
        let program = crate::ast::Program { template_records: [("Loader".to_string(), vec![field("n", "int"), field("dst", "__attribute__((address_space(3))) T *"), field("src", "const U *")])].into_iter().collect(), ..Default::default() };
        let out2 = field_address_spaces(ir, &program, &flat);
        assert!(out2.contains("%struct.Loader = type <{ i32, [4 x i8], float addrspace(3)*, i8* }>"), "{out2}");
        assert!(out.contains("%struct.Loader = type <{ i32, [4 x i8], float addrspace(3)*, i8 addrspace(1)* }>"), "{out}");
        assert!(out.contains("%struct.Other = type { float* }"), "{out}");
        assert_eq!(typed_constant("getelementptr inbounds ([32 x float], [32 x float]* addrspacecast ([32 x float] addrspace(3)* @g to [32 x float]*), i64 0, i64 0)", 3).as_deref(), Some("getelementptr inbounds ([32 x float], [32 x float] addrspace(3)* @g, i64 0, i64 0)"));
        assert_eq!(typed_constant("addrspacecast (float addrspace(3)* @g to float*)", 3).as_deref(), Some("@g"));
        assert_eq!(typed_constant("addrspacecast (float addrspace(1)* @g to float*)", 3), None);
        assert!(out.contains("  %__fs1 = addrspacecast float* %v to float addrspace(3)*\n  store float addrspace(3)* %__fs1, float addrspace(3)** %d.as, align 8\n"), "{out}");
        assert!(out.contains("  %p.as = load float addrspace(3)*, float addrspace(3)** %d.as, align 8\n"), "{out}");
    }

    #[test]
    fn struct_pointer_fields_get_their_address_spaces() {
        let ir = "%struct.Args = type { float*, i32*, float }\ndefine void @f(%struct.Args* %a) {\n  %d = getelementptr inbounds %struct.Args, %struct.Args* %a, i32 0, i32 0\n  %p = load float*, float** %d, align 8, !tbaa !1\n  %v = load float, float* %p, align 4\n  ret void\n}\n";
        let field = |ty: &str| crate::ast::Param { name: String::new(), ty: ty.into(), desugared: ty.into(), attrs: vec![], stage_in: false, coherent: None, count: None, tparam: false };
        let records = [("Args".to_string(), vec![field("__attribute__((address_space(1))) float *"), field("__attribute__((address_space(2))) uint &"), field("float")])].into_iter().collect();
        let program = crate::ast::Program { records, ..Default::default() };
        let out = field_address_spaces(ir, &program, &Default::default());
        assert!(out.contains("%struct.Args = type { float addrspace(1)*, i32 addrspace(2)*, float }"), "{out}");
        assert!(out.contains("  %d.as = getelementptr inbounds %struct.Args, %struct.Args* %a, i32 0, i32 0\n  %d = bitcast float addrspace(1)** %d.as to float**\n"), "{out}");
        assert!(out.contains("  %p.as = load float addrspace(1)*, float addrspace(1)** %d.as, align 8, !tbaa !1\n  %p = addrspacecast float addrspace(1)* %p.as to float*\n"), "{out}");
    }

    #[test]
    fn a_struct_vector_field_keeps_the_char_tag() {
        let ir = "define void @f(%struct.S* %s, <4 x float>* %p) {\n  %f = getelementptr inbounds %struct.S, %struct.S* %s, i32 0, i32 1\n  %a = load <4 x float>, <4 x float>* %f, align 16, !tbaa !5\n  %b = load <4 x float>, <4 x float>* %p, align 16, !tbaa !5\n  ret void\n}\n!3 = !{!\"omnipotent char\", !4, i64 0}\n!4 = !{!\"Simple C++ TBAA\"}\n!5 = !{!3, !3, i64 0}\n";
        let out = vector_tbaa(ir, &[]);
        assert!(out.contains("%a = load <4 x float>, <4 x float>* %f, align 16, !tbaa !5"), "{out}");
        assert!(out.contains("%b = load <4 x float>, <4 x float>* %p, align 16, !tbaa !7"), "{out}");
        assert!(out.contains("!6 = !{!\"float\", !3, i64 0}"), "{out}");
    }

    #[test]
    fn struct_copy_vector_fields_get_element_tags() {
        let ir = "  %v = load <2 x float>, <2 x float>* %p, align 16, !tbaa.struct !1\n!1 = !{i64 0, i64 8, !2, i64 16, i64 16, !2}\n!2 = !{!3, !3, i64 0}\n!3 = !{!\"omnipotent char\", !4, i64 0}\n!4 = !{!\"Simple C++ TBAA\"}\n";
        let out = vector_tbaa(ir, &[vec![(0, 8, Some("float".into())), (16, 16, Some("float".into()))]]);
        assert!(out.contains("!1 = !{i64 0, i64 8, !6, i64 16, i64 16, !6}"));
        assert!(out.contains("!5 = !{!\"float\", !3, i64 0}"));
    }

    #[test]
    fn packed_vectors_are_bare_arrays() {
        let ir = "%\"struct.metal::__packed\" = type { [3 x float] }\n%struct.V = type { %\"struct.metal::__packed\", float }\n@g = internal addrspace(2) constant %\"struct.metal::__packed\" { [3 x float] [float 1.0, float 2.0, float 3.0] }, align 4\ndefine void @f(%struct.V addrspace(1)* %p, %\"struct.metal::__packed\" addrspace(1)* %q) {\n  %a = getelementptr inbounds %struct.V, %struct.V addrspace(1)* %p, i64 %i, i32 0, i32 0, i64 2\n  %b = getelementptr inbounds %\"struct.metal::__packed\", %\"struct.metal::__packed\" addrspace(1)* %q, i64 1, i32 0, i64 0\n  ret void\n}\n";
        let out = unwrap_packed(ir);
        assert!(out.contains("%struct.V = type { [3 x float], float }"));
        assert!(out.contains("@g = internal addrspace(2) constant [3 x float] [float 1.0, float 2.0, float 3.0], align 4"));
        assert!(out.contains("%a = getelementptr inbounds %struct.V, %struct.V addrspace(1)* %p, i64 %i, i32 0, i64 2"));
        assert!(out.contains("%b = getelementptr inbounds [3 x float], [3 x float] addrspace(1)* %q, i64 1, i64 0"));
        assert!(!out.contains("__packed"));
    }

    #[test]
    fn a_members_program_scope_definition_is_an_external_constant() {
        let ir = "@_ZN1WILi6EE2wtE = weak_odr dso_local local_unnamed_addr constant [2 x float] [float 1.0, float 2.0], comdat, align 4\n@k = internal constant i32 1, align 4\n@_ZN3MaxIfE4initE = linkonce_odr dso_local constant float 0.0, comdat, align 4\n";
        let out = member_constants(ir);
        assert!(out.contains("@_ZN1WILi6EE2wtE = local_unnamed_addr constant [2 x float] [float 1.0, float 2.0], align 4\n"), "{out}");
        assert!(out.contains("@k = internal constant i32 1, align 4"), "{out}");
        assert!(out.contains("@_ZN3MaxIfE4initE = linkonce_odr dso_local constant float 0.0, comdat, align 4"), "{out}");
    }

    #[test]
    fn a_thread_pointer_to_device_pointers_and_its_callers_arrays_are_typed_together() {
        let user = [("g".to_string(), crate::mangle::Xcode { name: "g".into(), spaces: vec![None], inner: vec![Some(1)] })].into_iter().collect();
        let ir = "define linkonce_odr void @g(i16** noundef %x) {\nentry:\n  %p = getelementptr inbounds i16*, i16** %x, i64 1\n  %q = load i16*, i16** %p, align 8\n  ret void\n}\n\
define void @k(i16 addrspace(1)* %d) {\nentry:\n  %a = alloca [2 x i16*], align 8\n  %e = getelementptr inbounds [2 x i16*], [2 x i16*]* %a, i64 0, i64 0\n  %f = addrspacecast i16 addrspace(1)* %d to i16*\n  store i16* %f, i16** %e, align 8\n  call void @g(i16** noundef nonnull %e)\n  ret void\n}\n";
        let out = pointer_array_params(ir, &user);
        assert!(out.contains("define linkonce_odr void @g(i16 addrspace(1)** noundef %x) {"), "{out}");
        assert!(out.contains("  %q.as = load i16 addrspace(1)*, i16 addrspace(1)** %p, align 8\n  %q = addrspacecast i16 addrspace(1)* %q.as to i16*"), "{out}");
        assert!(out.contains("%a = alloca [2 x i16 addrspace(1)*], align 8"), "{out}");
        assert!(out.contains("call void @g(i16 addrspace(1)** noundef nonnull %e)"), "{out}");
        // another caller passing a pointer it loaded: nothing is retyped, the array's caller's included
        let ir2 = format!("{ir}define void @h(i16*** %pp) {{\nentry:\n  %l = load i16**, i16*** %pp\n  call void @g(i16** %l)\n  ret void\n}}\n");
        assert_eq!(pointer_array_params(&ir2, &user), ir2);
    }

    #[test]
    fn collapsed_instances_split_only_where_every_space_is_certain() {
        let x = |name: &str, s: Vec<Option<u32>>| crate::mangle::Xcode { name: name.into(), spaces: s, ..Default::default() };
        let groups = [("d".to_string(), vec![x("d_tg", vec![Some(3)]), x("d_th", vec![None])])].into_iter().collect();
        let two = [("e".to_string(), vec![x("e_a", vec![Some(3), Some(1)]), x("e_b", vec![None, Some(1)])])].into_iter().collect::<std::collections::HashMap<_, _>>();
        let ir = "@g = internal addrspace(3) global [8 x float] undef\n\
define linkonce_odr void @d(float* %p) comdat {\n  store float 0.0, float* %p\n  ret void\n}\n\
define void @thread_caller() {\n  %a = alloca [8 x float]\n  %p = getelementptr inbounds [8 x float], [8 x float]* %a, i64 0, i64 0\n  call void @d(float* %p)\n  ret void\n}\n\
define void @tg_caller(float addrspace(3)* %t) {\n  %p = addrspacecast float addrspace(3)* %t to float*\n  call void @d(float* %p)\n  ret void\n}\n\
define void @select_caller(i1 %c, float addrspace(3)* %t) {\n  %a = alloca float\n  %q = addrspacecast float addrspace(3)* %t to float*\n  %p = select i1 %c, float* %a, float* %q\n  call void @d(float* %p)\n  ret void\n}\n\
define void @phi_caller(i1 %c, float addrspace(3)* %t) {\nentry:\n  %a = alloca float\n  %q = addrspacecast float addrspace(3)* %t to float*\n  br i1 %c, label %x, label %y\nx:\n  br label %y\ny:\n  %p = phi float* [ %a, %entry ], [ %q, %x ]\n  call void @d(float* %p)\n  ret void\n}\n\
define void @loaded_caller(float** %pp) {\n  %p = load float*, float** %pp\n  call void @d(float* %p)\n  ret void\n}\n";
        let (out, renames) = split_collapsed(ir, &groups);
        assert!(out.contains("define void @thread_caller() {\n  %a = alloca [8 x float]\n  %p = getelementptr inbounds [8 x float], [8 x float]* %a, i64 0, i64 0\n  call void @d.__inst1(float* %p)"), "{out}");
        assert!(out.contains("%p = addrspacecast float addrspace(3)* %t to float*\n  %__sc1 = addrspacecast float* %p to float addrspace(3)*\n  call void @d.__inst0(float addrspace(3)* %__sc1)"), "{out}");
        // a select or a phi of thread and threadgroup, and a loaded pointer, stay on the shared function
        assert!(out.contains("%p = select i1 %c, float* %a, float* %q\n  call void @d(float* %p)"), "{out}");
        assert!(out.contains("%p = phi float* [ %a, %entry ], [ %q, %x ]\n  call void @d(float* %p)"), "{out}");
        assert!(out.contains("%p = load float*, float** %pp\n  call void @d(float* %p)"), "{out}");
        assert!(out.contains("define linkonce_odr void @d.__inst0(float addrspace(3)* %p.sc) {\n  %p = addrspacecast float addrspace(3)* %p.sc to float*\n  store float 0.0, float* %p"), "{out}");
        assert!(out.contains("define linkonce_odr void @d.__inst1(float* %p) {\n  store float 0.0, float* %p"), "{out}");
        assert_eq!(renames.get("d.__inst0").map(String::as_str), Some("d_tg"));
        assert_eq!(renames.get("d.__inst1").map(String::as_str), Some("d_th"));
        // no clone from a partial match: one of two pointers' spaces unknown
        let ir2 = "define linkonce_odr void @e(float* %p, float* %q) {\n  ret void\n}\n\
define void @partial(float addrspace(3)* %t, float** %pp) {\n  %p = addrspacecast float addrspace(3)* %t to float*\n  %q = load float*, float** %pp\n  call void @e(float* %p, float* %q)\n  ret void\n}\n";
        let (out2, renames2) = split_collapsed(ir2, &two);
        assert!(out2.contains("call void @e(float* %p, float* %q)") && renames2.is_empty(), "{out2}");
    }

    #[test]
    fn a_float_select_has_fasts_flags_but_nnan_ninf() {
        let ir = "define float @f(float %a, float %b, i1 %c) #0 {\n  %r = call fast float @__msl_fast_fselect_f32(i1 noundef zeroext %c, float noundef %b, float noundef %a) #1\n  ret float %r\n}\n\ndeclare float @__msl_fast_fselect_f32(i1 noundef zeroext, float noundef, float noundef)\n\nattributes #0 = { \"no-infs-fp-math\"=\"true\" \"no-nans-fp-math\"=\"true\" \"unsafe-fp-math\"=\"true\" }\n";
        let out = fp_markers(ir);
        assert!(out.contains("  %r = select reassoc nsz arcp contract afn i1 %c, float %b, float %a\n"), "{out}");
        assert!(!out.contains("declare float @__msl_fast_fselect_f32"), "{out}");
        assert!(out.contains("\"no-infs-fp-math\"=\"false\" \"no-nans-fp-math\"=\"false\" \"unsafe-fp-math\"=\"true\""), "{out}");
    }

    #[test]
    fn constant_loads_are_invariant_during_o2_only() {
        let ir = "define void @f(float addrspace(2)* %c, float addrspace(1)* %d) {\n  %a = load float, float addrspace(2)* %c, align 4, !tbaa !1\n  %b = load float, float addrspace(1)* %d, align 4, !tbaa !1\n  ret void\n}\n!1 = !{!\"x\"}\n";
        let out = constant_loads_invariant(ir);
        assert!(out.contains("%a = load float, float addrspace(2)* %c, align 4, !invariant.load !2, !tbaa !1\n"));
        assert!(out.contains("%b = load float, float addrspace(1)* %d, align 4, !tbaa !1\n"));
        assert!(out.ends_with("!2 = !{}\n"));
        assert!(strip_invariant_loads(&out).contains("%a = load float, float addrspace(2)* %c, align 4, !tbaa !1\n"));
    }

    #[test]
    fn constant_memory_is_immutable_until_the_module_writes_it() {
        let kernel = "define void @k(i32 addrspace(2)* %a, i32 addrspace(1)* %o) {\n  %v = load i32, i32 addrspace(2)* %a, align 4\n  store i32 %v, i32 addrspace(1)* %o, align 4\n  ret void\n}\n";
        assert!(constant_memory_immutable(kernel));
        let init = "define internal void @_GLOBAL__sub_I_k.metal() section \"air.static_init\" {\n  %1 = load i32, i32 addrspace(2)* @_Z4FC_x.MTL_FC_INIT_0_i, align 4\n  store i32 %1, i32 addrspace(2)* @_ZL4FC_x, align 4\n  ret void\n}\n";
        assert!(!constant_memory_immutable(&format!("{kernel}{init}")));
    }

    #[test]
    fn an_inlined_return_goes_back_to_its_place() {
        let stage = "define internal void @_ZL1fv() {\nentry:\n  br label %for.cond\nfor.cond:\n  br i1 %c, label %for.body, label %for.cond.cleanup\nfor.cond.cleanup:\n  ret void\nfor.body:\n  br label %for.cond\n}\n";
        let home: std::collections::HashMap<String, String> = [("_ZL1fv".to_string(), "k".to_string())].into();
        let places = return_places(stage, &home);
        assert_eq!(places, vec![("k".to_string(), "_ZL1fv".to_string(), Some("for.cond".to_string()))]);
        let inlined = "define void @k() {\nentry:\n  %x.i = alloca i32, align 4\n  %y = alloca i32, align 4\n  call void @llvm.lifetime.start.p0i8(i64 4, i8* %0)\n  br label %for.cond.i\nfor.cond.i:\n  br i1 %c, label %for.body.i, label %_ZL1fv.exit\nfor.body.i:\n  br label %for.cond.i\n_ZL1fv.exit:\n  ret void\n}\n";
        let out = own_allocas_first(&place_inlined_returns(&drop_inliner_lifetimes(inlined), &places), &["k".to_string()]);
        assert_eq!(out, "define void @k() {\nentry:\n  %y = alloca i32, align 4\n  %x.i = alloca i32, align 4\n  br label %for.cond.i\nfor.cond.i:\n  br i1 %c, label %for.body.i, label %_ZL1fv.exit\n_ZL1fv.exit:\n  ret void\nfor.body.i:\n  br label %for.cond.i\n}\n");
    }

    #[test]
    fn a_threadgroup_variables_space_is_found_through_constant_expressions() {
        let g = "getelementptr inbounds ([16 x half], [16 x half]* addrspacecast ([16 x half] addrspace(3)* @_ZZ1kE2sk to [16 x half]*), i64 0, i64 0)";
        let body = format!("  %p = getelementptr inbounds half, half* {g}, i64 %i\n  %q = getelementptr inbounds half, half* %p, i64 8\n  %d = getelementptr inbounds half, half* %a, i64 1\n");
        assert_eq!(address_space_of(&body, "%q", 0).as_deref(), Some("3"));
        assert_eq!(address_space_of(&body, g, 0).as_deref(), Some("3"));
        assert_eq!(address_space_of(&body, "%d", 0), None);
    }

    #[test]
    fn local_pointer_arrays_hold_pointers_in_their_space() {
        let spaces: std::collections::HashMap<String, Option<u32>> = [("pm".to_string(), Some(1)), ("q".to_string(), Some(1))].into();
        let ir = "define void @f(half* %a, i64 %i) {\nentry:\n  %pm = alloca [2 x half*], align 8\n  %q = alloca [2 x half*], align 8\n  %0 = bitcast [2 x half*]* %pm to i8*\n  %arrayidx = getelementptr inbounds [2 x half*], [2 x half*]* %pm, i64 0, i64 %i\n  store half* %a, half** %arrayidx, align 8, !tbaa !3\n  %p = load half*, half** %arrayidx, align 8, !tbaa !3\n  %d = getelementptr inbounds [2 x half*], [2 x half*]* %q, i64 0, i64 0\n  call void @g(half** %d)\n  ret void\n}\n";
        let out = local_pointer_arrays(ir, &spaces);
        assert!(out.contains("  %pm = alloca [2 x half addrspace(1)*], align 8\n"), "{out}");
        assert!(out.contains("  %0 = bitcast [2 x half addrspace(1)*]* %pm to i8*\n"), "{out}");
        assert!(out.contains("  %arrayidx = getelementptr inbounds [2 x half addrspace(1)*], [2 x half addrspace(1)*]* %pm, i64 0, i64 %i\n"), "{out}");
        assert!(out.contains("  %__pa1.pm = addrspacecast half* %a to half addrspace(1)*\n  store half addrspace(1)* %__pa1.pm, half addrspace(1)** %arrayidx, align 8, !tbaa !3\n"), "{out}");
        assert!(out.contains("  %p.as = load half addrspace(1)*, half addrspace(1)** %arrayidx, align 8, !tbaa !3\n  %p = addrspacecast half addrspace(1)* %p.as to half*\n"), "{out}");
        // passed to a call: left as it is
        assert!(out.contains("  %q = alloca [2 x half*], align 8\n"), "{out}");
        assert!(out.contains("call void @g(half** %d)"), "{out}");
    }

    #[test]
    fn a_pointers_space_is_followed_through_a_local_stored_once() {
        let body = "  %slot = alloca i32*, align 8\n  %0 = addrspacecast i32 addrspace(3)* %tg to i32*\n  store i32* %0, i32** %slot, align 8\n  %l = load i32*, i32** %slot, align 8\n  %twice = alloca i32*, align 8\n  store i32* %0, i32** %twice, align 8\n  store i32* %a, i32** %twice, align 8\n  %m = load i32*, i32** %twice, align 8\n";
        assert_eq!(address_space_of(body, "%l", 0).as_deref(), Some("3"));
        let sel = "  %0 = addrspacecast i32 addrspace(3)* %tg to i32*\n  %c = icmp ugt i32 %n, 4\n  %s = select i1 %c, i32* %0, i32* null\n";
        assert_eq!(address_space_of(sel, "%s", 0).as_deref(), Some("3"));
        assert_eq!(address_space_of(body, "%m", 0), None);
    }

    #[test]
    fn a_null_beside_one_spaces_pointers_is_that_spaces() {
        let ir = "define void @f(i32 addrspace(3)* %tg, i1 %c) {\nentry:\n  %0 = addrspacecast i32 addrspace(3)* %tg to i32*\n  br i1 %c, label %t, label %j\nt:\n  %p = getelementptr inbounds i32, i32* %0, i64 8\n  br label %j\nj:\n  %cond = phi i32* [ %p, %t ], [ null, %entry ]\n  %s = select i1 %c, i32* null, i32* %p\n  %q = phi i32* [ %a, %t ], [ null, %entry ]\n  ret void\n}\n";
        let out = conditional_address_spaces(ir);
        assert!(out.contains("  %cond = phi i32* [ %p, %t ], [ addrspacecast (i32 addrspace(3)* null to i32*), %entry ]\n"), "{out}");
        assert!(out.contains("  %s = select i1 %c, i32* addrspacecast (i32 addrspace(3)* null to i32*), i32* %p\n"), "{out}");
        // one whose other values' space isn't known stays as it is
        assert!(out.contains("  %q = phi i32* [ %a, %t ], [ null, %entry ]\n"), "{out}");
        let cmp = conditional_address_spaces("define void @g(i32 addrspace(3)* %tg) {\n  %0 = addrspacecast i32 addrspace(3)* %tg to i32*\n  %z = icmp ne i32* %0, null\n  ret void\n}\n");
        assert!(cmp.contains("  %z.as = addrspacecast i32* %0 to i32 addrspace(3)*\n  %z = icmp ne i32 addrspace(3)* %z.as, null\n"), "{cmp}");
    }

    #[test]
    fn threadgroup_statics_are_in_address_space_3() {
        let ir = "@_ZZL1kPfE6shared = internal global [16 x float] zeroinitializer, section \"msl.threadgroup\", align 4\n@_ZZL1kPfE5pairs = internal global [4 x [2 x %struct.P]] zeroinitializer, section \"msl.threadgroup\", align 4\n@_ZZL1kPfE4hits = internal global i32 0, section \"msl.threadgroup\", align 4\ndefine void @_ZL1kPf(float* %p) {\n  %a = getelementptr inbounds [16 x float], [16 x float]* @_ZZL1kPfE6shared, i64 0, i64 1\n  store i32 1, i32* @_ZZL1kPfE4hits, align 4\n  ret void\n}\n";
        let out = threadgroup_statics(ir).unwrap();
        assert!(out.starts_with("@_ZZL1kPfE6shared = internal addrspace(3) global [16 x float] undef, align 4\n"), "{out}");
        assert!(out.contains("@_ZZL1kPfE5pairs = internal addrspace(3) global [4 x [2 x %struct.P]] zeroinitializer, align 4\n"), "{out}");
        assert!(out.contains("[16 x float]* addrspacecast ([16 x float] addrspace(3)* @_ZZL1kPfE6shared to [16 x float]*), i64 0, i64 1"), "{out}");
        assert!(out.contains("store i32 1, i32* addrspacecast (i32 addrspace(3)* @_ZZL1kPfE4hits to i32*), align 4"), "{out}");
    }

    #[test]
    fn values_moved_ahead_are_numbered_in_order() {
        let f = "define void @k(i32 %0) {\n  %2 = add i32 %0, 1\n  br label %b\nc:\n  %4 = add i32 %3, 1\n  ret void\nb:\n  %3 = add i32 %2, 1\n  br label %c\n}\n";
        assert_eq!(renumber_values(f), "define void @k(i32 %0) {\n  %2 = add i32 %0, 1\n  br label %b\nc:\n  %3 = add i32 %4, 1\n  ret void\nb:\n  %4 = add i32 %2, 1\n  br label %c\n}\n");
        let ordered = "define void @k() {\n  %0 = add i32 1, 1\n  %1 = add i32 %0, 1\n  ret void\n}\n";
        assert_eq!(renumber_values(ordered), ordered);
    }

    #[test]
    fn samplers_of_one_state_share_a_global() {
        let ir = "@__msl_sampler_0 = external addrspace(2) global [2 x i64], align 8\n@__msl_sampler_1 = external addrspace(2) global [2 x i64], align 8\n@__msl_sampler_2 = external addrspace(2) global [2 x i64], align 8\ndefine void @f() {\n  %a = load i64, i64 addrspace(2)* getelementptr ([2 x i64], [2 x i64] addrspace(2)* @__msl_sampler_1, i64 0, i64 0)\n  %b = load i64, i64 addrspace(2)* getelementptr ([2 x i64], [2 x i64] addrspace(2)* @__msl_sampler_2, i64 0, i64 0)\n  ret void\n}\n";
        let out = samplers(ir, &[5, 7, 5], (2, 8));
        assert!(out.contains("@__msl_sampler_0 = internal addrspace(2) constant [2 x i64] [i64 5, i64 0], align 8\n@__msl_sampler_1 = internal addrspace(2) constant [2 x i64] [i64 7, i64 0], align 8\ndefine"));
        assert!(out.contains("@__msl_sampler_1, i64 0, i64 0)\n  %b = load i64, i64 addrspace(2)* getelementptr ([2 x i64], [2 x i64] addrspace(2)* @__msl_sampler_0,"));
    }

    #[test]
    fn a_packed_element_is_read_with_no_tbaa() {
        let ir = "%\"struct.metal::__packed\" = type { [3 x float] }\n%struct.V = type { %\"struct.metal::__packed\", float }\ndefine void @f(%struct.V addrspace(1)* %p) {\n  %a = getelementptr inbounds %struct.V, %struct.V addrspace(1)* %p, i64 %i, i32 0, i32 0, i64 2\n  %x = load float, float addrspace(1)* %a, align 4, !tbaa !3, !alias.scope !5\n  %b = getelementptr inbounds %struct.V, %struct.V addrspace(1)* %p, i64 %i, i32 1\n  %y = load float, float addrspace(1)* %b, align 4, !tbaa !3\n  ret void\n}\ndefine void @g(float addrspace(1)* %a) {\n  %x = load float, float addrspace(1)* %a, align 4, !tbaa !3\n  ret void\n}\n";
        let out = unwrap_packed(ir);
        assert!(out.contains("%x = load float, float addrspace(1)* %a, align 4, !alias.scope !5\n"));
        assert!(out.contains("%y = load float, float addrspace(1)* %b, align 4, !tbaa !3\n"));
        assert!(out.contains("define void @g(float addrspace(1)* %a) {\n  %x = load float, float addrspace(1)* %a, align 4, !tbaa !3\n"));
    }


    #[test]
    fn vector_tags_keep_a_scalar_of_another_width() {
        let ir = "define void @f(<2 x i32> addrspace(1)* %p, <4 x half> addrspace(1)* %q, <2 x i16> addrspace(1)* %r, <2 x float> addrspace(1)* %s) {\n  %a = load <2 x i32>, <2 x i32> addrspace(1)* %p, align 8, !tbaa !5\n  %b = load <4 x half>, <4 x half> addrspace(1)* %q, align 8, !tbaa !7\n  %c = load <2 x i16>, <2 x i16> addrspace(1)* %r, align 4, !tbaa !9\n  %d = load <2 x float>, <2 x float> addrspace(1)* %s, align 8, !tbaa !11\n  ret void\n}\n!0 = !{!\"omnipotent char\", !1, i64 0}\n!1 = !{!\"Simple C++ TBAA\"}\n!4 = !{!\"long\", !0, i64 0}\n!5 = !{!4, !4, i64 0}\n!6 = !{!\"any pointer\", !0, i64 0}\n!7 = !{!6, !6, i64 0}\n!8 = !{!\"half\", !0, i64 0}\n!9 = !{!8, !8, i64 0}\n!10 = !{!\"float\", !0, i64 0}\n!11 = !{!10, !10, i64 0}\n";
        let out = vector_access_tbaa(ir);
        // `long` on `<2 x i32>` and `any pointer` on `<4 x half>` stay; `half` on `<2 x i16>` and `float` on
        // `<2 x float>` become `omnipotent char` (a new access tag, !12)
        assert!(out.contains("align 8, !tbaa !5\n"), "{out}");
        assert!(out.contains("align 8, !tbaa !7\n"), "{out}");
        assert!(out.contains("%c = load <2 x i16>, <2 x i16> addrspace(1)* %r, align 4, !tbaa !12\n"), "{out}");
        assert!(out.contains("%d = load <2 x float>, <2 x float> addrspace(1)* %s, align 8, !tbaa !12\n"), "{out}");
        assert!(out.contains("!12 = !{!0, !0, i64 0}"), "{out}");
    }
}

/// Xcode's front end declares a scalar conversion as it emits the function that
/// first makes it, so its declaration follows that function's definition.
pub fn place_scalar_conversions(ir: &str) -> String {
    let decl = regex!(r"(?m)^(?:; Function Attrs: .*\n)?declare [^@\n]*@(air\.convert\.[a-z]\.[a-z]+\d+\.[a-z]\.[a-z]+\d+)\(.*\n\n?");
    let decls: Vec<(String, String)> = decl.captures_iter(ir).map(|c| (c[1].to_string(), c[0].trim_end().to_string() + "\n\n")).collect();
    if decls.is_empty() {
        return ir.to_string();
    }
    let mut out = decl.replace_all(ir, "").to_string();
    // each function's end, in order, and what it calls
    let mut placed: Vec<&str> = Vec::new();
    let mut inserts: Vec<(usize, String)> = Vec::new();
    for (start, end) in crate::text::functions(&out) {
        let body = &out[start..end];
        let mut here: Vec<(usize, &(String, String))> = decls.iter().filter(|(n, _)| !placed.contains(&n.as_str())).filter_map(|d| body.find(&format!("@{}(", d.0)).map(|i| (i, d))).collect();
        here.sort_by_key(|x| x.0);
        if here.is_empty() {
            continue;
        }
        let text: String = here.iter().map(|(_, d)| format!("\n{}", d.1.trim_end())).collect::<String>() + "\n";
        placed.extend(here.iter().map(|(_, d)| d.0.as_str()));
        inserts.push((end, text));
    }
    for (at, text) in inserts.into_iter().rev() {
        out.insert_str(at, &text);
    }
    out
}

/// Xcode's splats insert into poison (instcombine leaves ours on undef when it
/// forms one from an element insert).
pub fn splat_poison(ir: &str) -> String {
    let lines: Vec<&str> = ir.lines().collect();
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    for i in 0..lines.len().saturating_sub(1) {
        let Some(c) = regex!(r"^(\s+(%[\w.]+) = insertelement (<\d+ x \w+>)) undef, (.*, i(?:32|64) 0)$").captures(lines[i]) else { continue };
        let shuffle = format!("shufflevector {} {}, {} ", &c[3], &c[2], &c[3]);
        if lines[i + 1].contains(&shuffle) && lines[i + 1].ends_with("zeroinitializer") {
            out[i] = format!("{} poison, {}", &c[1], &c[4]);
        }
    }
    out.join("\n") + if ir.ends_with('\n') { "\n" } else { "" }
}

/// Xcode lays out a packed vector (packed_float3 ...) as a bare array; ours is a
/// struct holding one (`metal::__packed`). Each such struct type becomes its
/// array: the index stepping into it goes from GEPs and extract/insertvalue,
/// a constant of it becomes the array constant, and its name the array type.
pub fn unwrap_packed(ir: &str) -> String {
    let defs: std::collections::HashMap<String, String> = regex!(r#"(?m)^(%[\w.]+|%"[^"]+") = type (.*)$"#).captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let packed: std::collections::HashMap<String, String> = defs
        .iter()
        .filter(|(n, _)| regex!(r#"^%"struct\.metal::__packed(?:\.\d+)?"$"#).is_match(n))
        .filter_map(|(n, b)| regex!(r"^\{ (\[\d+ x [^\]]+\]) \}$").captures(b).map(|c| (n.clone(), c[1].to_string())))
        .collect();
    if packed.is_empty() {
        return ir.to_string();
    }
    let fields = |t: &str| -> Vec<String> {
        let body = defs.get(t).map(String::as_str).unwrap_or(t);
        let inner = body.trim().trim_start_matches('<').trim_end_matches('>');
        inner.strip_prefix('{').and_then(|x| x.strip_suffix('}')).map(|x| split_args(x).into_iter().map(|f| f.trim().to_string()).collect()).unwrap_or_default()
    };
    let element = |t: &str| -> Option<String> { regex!(r"^[\[<]\d+ x (.*)[\]>]$").captures(t.trim()).map(|c| c[1].to_string()) };
    // walk the indices from `ty`, dropping the one into a packed struct
    let walk = |ty: &str, idx: &[String]| -> Vec<String> {
        let mut cur = ty.trim().to_string();
        let mut out = Vec::new();
        for i in idx {
            if let Some(a) = packed.get(&cur) {
                cur = a.clone();
                continue;
            }
            out.push(i.clone());
            let k = i.trim().rsplit(' ').next().and_then(|x| x.parse::<usize>().ok());
            cur = if cur.starts_with('[') || cur.starts_with('<') && !cur.starts_with("<{") {
                element(&cur).unwrap_or_default()
            } else {
                k.and_then(|k| fields(&cur).get(k).cloned()).unwrap_or_default()
            };
        }
        out
    };
    // whether the indices step past a packed struct into its array's element
    let into_element = |ty: &str, idx: &[String]| -> bool {
        let mut cur = ty.trim().to_string();
        for (n, i) in idx.iter().enumerate() {
            if let Some(a) = packed.get(&cur) {
                return n + 1 < idx.len() && !a.is_empty();
            }
            let k = i.trim().rsplit(' ').next().and_then(|x| x.parse::<usize>().ok());
            cur = if cur.starts_with('[') || cur.starts_with('<') && !cur.starts_with("<{") {
                element(&cur).unwrap_or_default()
            } else {
                k.and_then(|k| fields(&cur).get(k).cloned()).unwrap_or_default()
            };
        }
        false
    };
    // (function, pointer) of each packed element: Xcode reads one with no TBAA
    let mut elements: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut function = 0;
    let gep = regex!(r"getelementptr (inbounds )?(\(?)");
    let mut out = String::with_capacity(ir.len());
    for line in ir.lines() {
        let mut l = line.to_string();
        if l.starts_with("define ") {
            function += 1;
        }
        if let Some(c) = regex!(r"^\s+(%[\w.]+) = getelementptr (?:inbounds )?(.*)$").captures(&l) {
            let args = split_args(c[2].split(", !").next().unwrap());
            if args.len() >= 3 && into_element(args[0].trim(), &args[3..]) {
                elements.insert((function, c[1].to_string()));
            }
        }
        // instruction and constant-expression GEPs
        let mut from = 0;
        while let Some(m) = gep.find_at(&l.clone(), from) {
            let start = m.end();
            let (args_s, end) = if l[m.start()..m.end()].ends_with('(') {
                let close = balanced(l.as_bytes(), m.end() - 1, b'(', b')');
                (l[start..close - 1].to_string(), close - 1)
            } else {
                let tail = l[start..].split(", !").next().unwrap().to_string();
                (tail.clone(), start + tail.len())
            };
            let args = split_args(&args_s);
            if args.len() >= 3 {
                let ty = args[0].trim().to_string();
                let idx: Vec<String> = args[2..].to_vec();
                let kept = walk(&ty, &idx[1..]);
                if kept.len() + 1 != idx.len() {
                    let mut new_args = vec![args[0].trim().to_string(), args[1].trim().to_string(), idx[0].trim().to_string()];
                    new_args.extend(kept.iter().map(|x| x.trim().to_string()));
                    l = format!("{}{}{}", &l[..start], new_args.join(", "), &l[end..]);
                }
            }
            from = start;
        }
        if let Some(c) = regex!(r"^(\s+%[\w.]+ = (?:extractvalue|insertvalue) )(.*)$").captures(&l) {
            let args = split_args(&c[2]);
            let is_insert = l.contains("insertvalue");
            let n = if is_insert { 2 } else { 1 };
            if args.len() > n {
                let agg = args[0].trim();
                let ty = agg.rsplit_once(' ').map(|x| x.0).unwrap_or(agg);
                let kept = walk(ty, &args[n..]);
                if kept.len() != args.len() - n {
                    let mut new_args: Vec<String> = args[..n].iter().map(|x| x.trim().to_string()).collect();
                    new_args.extend(kept.iter().map(|x| x.trim().to_string()));
                    l = format!("{}{}", &c[1], new_args.join(", "));
                }
            }
        }
        out.push_str(&l);
        out.push('\n');
    }
    if !elements.is_empty() {
        let mut function = 0;
        out = out
            .lines()
            .map(|l| {
                if l.starts_with("define ") {
                    function += 1;
                }
                match regex!(r"^(\s+%[\w.]+ = load [^,]+, [^,]*\* (%[\w.]+), align \d+), !tbaa !\d+(.*)$").captures(l) {
                    Some(c) if elements.contains(&(function, c[2].to_string())) => format!("{}{}\n", &c[1], &c[3]),
                    _ => format!("{l}\n"),
                }
            })
            .collect();
    }
    // constants: `%"...__packed" { [N x T] [...] }` -> `[N x T] [...]`
    let mut names: Vec<&String> = packed.keys().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for n in &names {
        let pat = format!("{n} {{ ");
        while let Some(i) = out.find(&pat) {
            let open = i + n.len() + 1;
            let close = balanced(out.as_bytes(), open, b'{', b'}');
            let inner = out[open + 1..close - 1].trim().to_string();
            out.replace_range(i..close, &inner);
        }
    }
    // TBAA: a struct's packed member is its element type, as in Xcode's modules
    let char_id = regex!(r#"(?m)^!(\d+) = !\{!"omnipotent char", !\d+, i64 0\}$"#).captures(&out).map(|c| c[1].to_string());
    if let Some(char_id) = char_id {
        let nodes: Vec<(String, String)> = regex!(r#"(?m)^!(\d+) = !\{!"_ZTSN5metal8__packedI(\w+?)Li\dEEE", !\d+, i64 0\}$"#).captures_iter(&out).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        let mut next = regex!(r"(?m)^!(\d+) = ").captures_iter(&out).map(|c| c[1].parse::<usize>().unwrap()).max().unwrap_or(0) + 1;
        let mut extra = String::new();
        for (id, mangled) in nodes {
            let name = match mangled.as_str() {
                "f" => "float",
                "DF16_" => "half",
                "DF16b" => "bfloat",
                "i" | "j" => "int",
                "s" | "t" => "short",
                "l" | "m" => "long",
                _ => continue,
            };
            let existing = Regex::new(&format!(r#"(?m)^!(\d+) = !\{{!"{name}", !{char_id}, i64 0\}}$"#)).unwrap().captures(&out).map(|c| c[1].to_string());
            let elem = existing.unwrap_or_else(|| {
                let n = next;
                next += 1;
                extra += &format!("!{n} = !{{!\"{name}\", !{char_id}, i64 0}}\n");
                n.to_string()
            });
            let re = Regex::new(&format!(r"(?m)^(!\d+ = !\{{!\x22_ZTS.*?)!{id}\b")).unwrap();
            loop {
                let next_out = re.replace_all(&out, format!("${{1}}!{elem}").as_str()).to_string();
                if next_out == out {
                    break;
                }
                out = next_out;
            }
        }
        out += &extra;
    }
    // the types themselves
    for n in names {
        out = regex!(r"(?m)^%.*= type .*$").replace_all(&out, |c: &regex::Captures| if c[0].starts_with(&format!("{n} = type")) { String::new() } else { c[0].to_string() }).to_string();
        out = out.replace(n.as_str(), &packed[n]);
    }
    out
}

/// Xcode's front end initialises a `constant` matrix global at run time (a
/// constructor call), which its optimiser then evaluates: the module keeps an
/// empty `@llvm.global_ctors` after its globals, and a function that read the
/// matrix stays `readonly` where it would be `readnone` (probes of 2026-12-07:
/// float3x3, half3x3, float2x2 and float4x4 globals; a float3, an array and a
/// struct are folded at compile time). Our front end folds the matrix, so this
/// adds the two marks; `readers` are the entry points whose stage functions read
/// such a global.
pub fn matrix_constant_marks(ir: &str, has_matrix: bool, readers: &[String]) -> String {
    if !has_matrix {
        return ir.to_string();
    }
    let mut ir = ir.to_string();
    if !ir.contains("@llvm.global_ctors") {
        let line = "@llvm.global_ctors = appending global [0 x { i32, void ()*, i8* }] zeroinitializer\n";
        let after_globals = regex!(r"(?m)^@[^\n]* = [^\n]*\n").find_iter(&ir).last().map(|m| m.end());
        let at = after_globals.unwrap_or_else(|| regex!(r"(?m)^target triple = [^\n]*\n\n").find(&ir).map_or(0, |m| m.end()));
        ir.insert_str(at, &if after_globals.is_some() { line.to_string() } else { format!("{line}\n") });
    }
    let groups: Vec<(String, String)> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(&ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let mut next = groups.iter().map(|g| g.0.parse::<usize>().unwrap()).max().map_or(0, |n| n + 1);
    for e in readers {
        let def = Regex::new(&format!(r#"(?m)^(define [^\n]*@"?{}"?\([^\n]*\) [^\n]*?)#(\d+)( \{{)$"#, regex::escape(e))).unwrap();
        let Some(c) = def.captures(&ir) else { continue };
        let Some((_, attrs)) = groups.iter().find(|g| g.0 == c[2]) else { continue };
        if !attrs.split(' ').any(|a| a == "readnone" || a == "argmemonly") {
            continue;
        }
        // it read the global: readonly, and not argmemonly (q5's fragment function)
        let new_attrs = attrs.replace("readnone", "readonly").replace("argmemonly ", "");
        let (head, tail) = (c[1].to_string(), c[3].to_string());
        ir = def.replace(&ir, format!("{head}#{next}{tail}").as_str()).to_string();
        ir.push_str(&format!("attributes #{next} = {{ {new_attrs} }}\n"));
        next += 1;
    }
    ir
}

/// Entry points in a namespace named as Xcode names them: `"ns::f"`, in the
/// define, the air.* metadata and the alias-scope domain (probes of
/// 2026-12-07: petal::scale, petal::inner::twice; the metallib lists them so).
pub fn qualify_entries(ir: &str, qualified: &[(String, String)]) -> String {
    let mut ir = ir.to_string();
    for (name, full) in qualified {
        let sym = Regex::new(&format!(r"@{}\b", regex::escape(name))).unwrap();
        ir = sym.replace_all(&ir, format!("@\"{full}\"").as_str()).to_string();
        ir = ir.replace(&format!("air-alias-scopes({name})"), &format!("air-alias-scopes({full})"));
    }
    ir
}

/// Floating-point operations the stdlib marks (`__msl_precise_fsub_*`, modf's
/// fraction; `__msl_precise_fdiv`, precise::divide; `__msl_fast_fdiv`,
/// fast::divide): the operation with the flags Xcode gives it, and the
/// function's fp attributes turned off as Xcode's are (probes q6/q7/q13 of
/// 2026-12-07: a precise operation turns "unsafe-fp-math", no-infs, no-nans and
/// no-signed-zeros to "false", fast::divide no-infs and no-nans; approx-func
/// stays true); the inliner ANDs them into the caller's. Clang 15's
/// float_control pragma is not supported on spir64.
pub fn fp_markers(ir: &str) -> String {
    let call = regex!(r"(?m)^(\s+)(%[\w.]+) = (?:tail )?call (?:fast )?(?:noundef )?(float|half|<\d+ x (?:float|half)>) @(?:__msl_|_Z(?:N5metal)?\d+__msl_)(precise|fast)_(fsub|fdiv)\w*\((?:float|half|<\d+ x (?:float|half)>) (?:noundef )?(%[\w.]+|<[^>]*>|[-+\w.]+), (?:float|half|<\d+ x (?:float|half)>) (?:noundef )?(%[\w.]+|<[^>]*>|[-+\w.]+)\)(?: #\d+)?$");
    // select on a float: a select with fast's flags but nnan and ninf, the function's no-infs and no-nans off
    let select = regex!(r"(?m)^(\s+)(%[\w.]+) = (?:tail )?call (?:fast )?(?:noundef )?float @__msl_fast_fselect_f32\(i1 (?:noundef )?(?:zeroext )?(%[\w.]+|true|false), float (?:noundef )?(%[\w.]+|[-+\w.]+), float (?:noundef )?(%[\w.]+|[-+\w.]+)\)(?: #\d+)?$");
    if !call.is_match(ir) && !select.is_match(ir) {
        return ir.to_string();
    }
    let groups: Vec<(String, String)> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let mut next = groups.iter().map(|g| g.0.parse::<usize>().unwrap()).max().map_or(0, |n| n + 1);
    let mut made: Vec<(String, Vec<&str>, usize)> = Vec::new();
    let mut added = String::new();
    let out = map_functions(ir, |f| {
        if !call.is_match(f) && !select.is_match(f) {
            return f.to_string();
        }
        let mut off: Vec<&str> = Vec::new();
        for c in call.captures_iter(f) {
            for k in if &c[4] == "precise" { &["no-infs-fp-math", "no-nans-fp-math", "no-signed-zeros-fp-math", "unsafe-fp-math"][..] } else { &["no-infs-fp-math", "no-nans-fp-math"][..] } {
                if !off.contains(k) {
                    off.push(k);
                }
            }
        }
        if select.is_match(f) {
            for k in ["no-infs-fp-math", "no-nans-fp-math"] {
                if !off.contains(&k) {
                    off.push(k);
                }
            }
        }
        let f = call
            .replace_all(f, |c: &Captures| {
                let flags = if &c[4] == "fast" { "reassoc nsz arcp contract afn " } else { "" };
                format!("{}{} = {} {flags}{} {}, {}", &c[1], &c[2], &c[5], &c[3], &c[6], &c[7])
            })
            .to_string();
        let f = select
            .replace_all(&f, |c: &Captures| format!("{}{} = select reassoc nsz arcp contract afn i1 {}, float {}, float {}", &c[1], &c[2], &c[3], &c[4], &c[5]))
            .to_string();
        let def = regex!(r"(?m)^(define [^\n]*\) [^\n]*?)#(\d+)( (?:comdat )?\{)$");
        let Some(c) = def.captures(&f) else { return f };
        let old = c[2].to_string();
        let id = match made.iter().find(|m| m.0 == old && m.1 == off) {
            Some(m) => m.2,
            None => {
                let Some((_, attrs)) = groups.iter().find(|g| g.0 == old) else { return f };
                let mut a = attrs.to_string();
                for k in &off {
                    a = a.replace(&format!("\"{k}\"=\"true\""), &format!("\"{k}\"=\"false\""));
                }
                added.push_str(&format!("attributes #{next} = {{ {a} }}\n"));
                made.push((old, off.clone(), next));
                next += 1;
                next - 1
            }
        };
        let (head, tail) = (c[1].to_string(), c[3].to_string());
        def.replace(&f, format!("{head}#{id}{tail}").as_str()).to_string()
    });
    // the markers' declarations, once nothing calls them
    let decl = regex!(r"(?m)^(?:; Function Attrs: [^\n]*\n)?declare [^\n]*@((?:__msl_|_Z(?:N5metal)?\d+__msl_)(?:precise|fast)_(?:fsub|fdiv|fselect)\w*)\([^\n]*\n\n?");
    let out = decl.replace_all(&out, |c: &Captures| if Regex::new(&format!(r"\bcall\b[^\n]*@{}\(", regex::escape(&c[1]))).unwrap().is_match(&out) { c[0].to_string() } else { String::new() }).to_string();
    out + &added
}

/// The intrinsic of a builtin the user's code calls directly (`__metal_cos(x,
/// m)`) is declared right after the first entry point calling it so, not with
/// the stdlib's at the end of the module (q14 of 2026-12-07: Xcode emits the
/// builtin in the entry point itself, the wrappers' deferred). `direct` lists
/// (entry point, builtin name) in module order.
pub fn direct_builtin_declares(ir: &str, direct: &[(String, String)]) -> String {
    let mut ir = ir.to_string();
    for (entry, f) in direct {
        let Some(def) = Regex::new(&format!(r#"(?m)^define [^\n]*@"?{}"?\("#, regex::escape(entry))).unwrap().find(&ir) else { continue };
        let Some(end) = ir[def.start()..].find("\n}\n").map(|i| def.start() + i + 3) else { continue };
        let body = &ir[def.start()..end];
        let Some(c) = Regex::new(&format!(r"\bcall [^\n]*@(air\.(?:fast_)?{}\.[\w.]+)\(", regex::escape(f))).unwrap().captures(body) else { continue };
        let name = c[1].to_string();
        let decl = Regex::new(&format!(r"(?m)^(?:; Function Attrs: [^\n]*\n)?declare [^\n]*@{}\([^\n]*\n\n?", regex::escape(&name))).unwrap();
        let Some(d) = decl.find(&ir) else { continue };
        if d.start() < end {
            continue;
        }
        let block = d.as_str().trim_end_matches('\n').to_string() + "\n\n";
        ir.replace_range(d.range(), "");
        let at = if ir[end..].starts_with('\n') { end + 1 } else { end };
        ir.insert_str(at, &block);
    }
    ir
}
