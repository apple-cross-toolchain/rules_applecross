//! `metallib`: link AIR modules into a metallib. Everything comes from each
//! module itself (its text form, from llvm-dis): the function list from
//! !air.kernel/vertex/fragment, and the public metadata (VATT/VATY, CNST) from
//! its descriptors and function constants.

use crate::container::{block, tagged, wrap, Function, Library};
use crate::target::Target;
use crate::text::{find_define, split_args};
use crate::types::mtl_data_type;
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::LazyLock;

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

struct Module {
    nodes: HashMap<String, String>,
    named: HashMap<String, Vec<String>>,
}

impl Module {
    fn parse(ir: &str) -> Module {
        let nodes = regex!(r"(?m)^(![0-9]+) = (?:distinct )?(!\{.*\})$").captures_iter(ir).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        let named = regex!(r"(?m)^!([a-z][\w.]*) = !\{(.*)\}$")
            .captures_iter(ir)
            .map(|c| (c[1].to_string(), regex!(r"![0-9]+").find_iter(&c[2]).map(|m| m.as_str().to_string()).collect()))
            .collect();
        Module { nodes, named }
    }
    fn node(&self, r: &str) -> &str {
        self.nodes.get(r).map(String::as_str).unwrap_or("")
    }
    /// The elements of `!{a, b, ...}`.
    fn items(&self, r: &str) -> Vec<String> {
        let n = self.node(r);
        split_args(n.strip_prefix("!{").and_then(|x| x.strip_suffix('}')).unwrap_or(""))
    }
}

fn unquote(s: &str) -> &str {
    s.trim().trim_start_matches('!').trim_matches('"')
}

/// One function's public metadata, as Xcode's metallib writes it.
fn public(ir: &str, m: &Module, name: &str, stage: &str, descs: &[String]) -> Vec<u8> {
    let (sig, body) = find_define(ir, name).unwrap_or(("", ""));
    let pnames: Vec<String> = split_args(sig).iter().map(|a| a.rsplit(' ').next().unwrap().to_string()).collect();
    let used = |k: usize| pnames.get(k).map(|n| Regex::new(&format!(r"{}\b", regex::escape(n))).unwrap().is_match(body)).unwrap_or(true);
    let mut tags = Vec::new();
    if stage == "vertex" {
        let (mut vatt, mut vaty, mut count) = (Vec::new(), Vec::new(), 0u16);
        for d in descs {
            let items = m.items(d);
            if items.get(1).map(|x| unquote(x)) != Some("air.vertex_input") {
                continue;
            }
            let arg: usize = items[0].trim_start_matches("i32 ").parse().unwrap_or(0);
            let loc: u16 = items[3].trim_start_matches("i32 ").parse().unwrap_or(0);
            let field = |key: &str| items.iter().position(|x| unquote(x) == key).and_then(|i| items.get(i + 1)).map(|x| unquote(x).to_string()).unwrap_or_default();
            vatt.extend_from_slice(field("air.arg_name").as_bytes());
            vatt.push(0);
            vatt.extend_from_slice(&(loc | if used(arg) { 0x8000 } else { 0 }).to_le_bytes());
            vaty.push(mtl_data_type(&field("air.arg_type_name")));
            count += 1;
        }
        if count > 0 {
            let mut a = count.to_le_bytes().to_vec();
            a.extend(vatt);
            let mut t = count.to_le_bytes().to_vec();
            t.extend(vaty);
            tags.push(tagged(b"VATT", &a));
            tags.push(tagged(b"VATY", &t));
        }
    }
    // function constants this function reads, in index order: and those its arguments' predicates are
    // set from (a constant only an argument is bound on, `use_mode = mode > 1`'s mode: probe q58, 2026-12-21)
    let pred_inits = {
        let mut preds = std::collections::BTreeSet::new();
        let (mut todo, mut seen): (Vec<String>, std::collections::HashSet<String>) = (descs.to_vec(), Default::default());
        while let Some(r) = todo.pop() {
            if !seen.insert(r.clone()) {
                continue;
            }
            let n = m.node(&r);
            preds.extend(regex!(r"@(__metal_implicit_fc_pred_\d+)\b").captures_iter(n).map(|c| c[1].to_string()));
            todo.extend(regex!(r"![0-9]+").find_iter(n).map(|x| x.as_str().to_string()));
        }
        predicate_inits(ir, &preds)
    };
    let mut cnst = Vec::new();
    for r in m.named.get("air.function_constants").into_iter().flatten() {
        let items = m.items(r);
        if items.len() < 4 {
            continue;
        }
        let init = regex!(r"@([\w.]+)").captures(&items[0]).map(|c| c[1].to_string()).unwrap_or_default();
        let (ty, cname) = (unquote(&items[1]).to_string(), unquote(&items[2]).to_string());
        let idx: u16 = items[3].trim_start_matches("i32 ").parse().unwrap_or(0);
        // the constant's global: `_ZL<n><name>`, or `_ZN<ns parts…>L<n><name>E` for `ns::name` (MetalPetal's)
        let parts: Vec<&str> = cname.split("::").collect();
        let mangled = if parts.len() == 1 { format!("_ZL{}{}", cname.len(), cname) } else { format!("_ZN{}L{}{}E", parts[..parts.len() - 1].iter().map(|p| format!("{}{}", p.len(), p)).collect::<String>(), parts[parts.len() - 1].len(), parts[parts.len() - 1]) };
        let copy = Regex::new(&format!(r"@{}\b", regex::escape(&mangled))).unwrap();
        if !copy.is_match(body) && !pred_inits.contains(&init) && !pred_inits.contains(&mangled) {
            continue;
        }
        let checked = ir.lines().any(|l| l.contains("air.is_function_constant_defined(") && l.contains(&format!("@{init}")));
        cnst.push((idx, cname, ty, checked));
    }
    if !cnst.is_empty() {
        cnst.sort_by_key(|c| c.0);
        let mut data = (cnst.len() as u16).to_le_bytes().to_vec();
        for (idx, cname, ty, checked) in cnst {
            data.extend_from_slice(cname.as_bytes());
            data.push(0);
            data.push(mtl_data_type(&ty));
            data.extend_from_slice(&idx.to_le_bytes());
            data.push(if checked { 0 } else { 1 });
        }
        tags.push(tagged(b"CNST", &data));
    }
    block(&tags)
}

/// The function constants' initializers the static initializer sets `preds` from: what each predicate's
/// stored value is computed from, back to the loads.
fn predicate_inits(ir: &str, preds: &std::collections::BTreeSet<String>) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    if preds.is_empty() {
        return out;
    }
    // the static initializers (found directly: MLX's modules are large, and this runs per function)
    let mut at = 0;
    while let Some(p) = ir[at..].find("section \"air.static_init\"") {
        let s = ir[..at + p].rfind("\ndefine ").map_or(0, |d| d + 1);
        let e = ir[at + p..].find("\n}").map_or(ir.len(), |q| at + p + q + 2);
        at = e;
        let f = &ir[s..e];
        let defs: HashMap<&str, &str> = f.lines().filter_map(|l| regex!(r"^\s*(%[\w.]+) = (.*)$").captures(l).map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()))).collect();
        for c in regex!(r"store i8 (%[\w.]+), i8 addrspace\(2\)\* @(__metal_implicit_fc_pred_\d+),").captures_iter(f) {
            if !preds.contains(&c[2]) {
                continue;
            }
            let (mut todo, mut seen) = (vec![c.get(1).unwrap().as_str()], std::collections::HashSet::new());
            while let Some(v) = todo.pop() {
                if !seen.insert(v) {
                    continue;
                }
                let Some(d) = defs.get(v) else { continue };
                out.extend(regex!(r"@([\w.]+)").captures_iter(d).map(|g| g[1].to_string()).filter(|g| !g.starts_with("air.")));
                todo.extend(regex!(r"%[\w.]+").find_iter(d).map(|x| x.as_str()));
            }
        }
    }
    out
}

/// One function's module, as metallib writes it: the function and what it
/// refers to, its stage list naming it alone, and its name as the source file.
pub fn extract(ir: &str, name: &str) -> String {
    Split::new(ir).extract(name)
}

/// A module's text split once, for each of its functions' modules (MLX's binary.metal has
/// hundreds of entry points: splitting and scanning the whole text for each was cubic).
pub struct Split {
    header: Vec<String>,
    /// top-level entities: (symbol defined, text including its attribute comment)
    entities: Vec<(Option<String>, String)>,
    /// each entity's references: symbol -> how many times
    refs: Vec<HashMap<String, u32>>,
    /// the entities defining each symbol
    by_sym: HashMap<String, Vec<usize>>,
    named: Vec<String>,
    rest: Vec<String>,
    m: Module,
    /// numbered metadata (the lines of `rest` starting with `!`): its id, the symbols it names
    node_ids: Vec<String>,
    node_syms: Vec<Vec<String>>,
    /// the nodes referring to each node
    referrers: HashMap<String, Vec<usize>>,
}

impl Split {
    pub fn new(ir: &str) -> Split {
    let mut header = Vec::new();
    let mut entities: Vec<(Option<String>, String)> = Vec::new();
    let mut named = Vec::new();
    let mut rest = Vec::new();
    let mut lines = ir.lines().peekable();
    let mut comment = String::new();
    while let Some(l) = lines.next() {
        if l.starts_with("; Function Attrs:") {
            comment = format!("{l}\n");
        } else if l.starts_with("define ") {
            let mut t = std::mem::take(&mut comment) + l + "\n";
            for b in lines.by_ref() {
                t += b;
                t += "\n";
                if b == "}" {
                    break;
                }
            }
            entities.push((regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)\(").captures(l).map(|c| c[1].to_string()), t));
        } else if l.starts_with("declare ") {
            entities.push((regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)\(").captures(l).map(|c| c[1].to_string()), std::mem::take(&mut comment) + l + "\n"));
        } else if l.starts_with('@') {
            entities.push((regex!(r"^@([-\w.$]+|\x22[^\x22]*\x22) =").captures(l).map(|c| c[1].to_string()), format!("{l}\n")));
        } else if regex!(r"^![a-z]").is_match(l) {
            named.push(l.to_string());
        } else if l.starts_with('!') || l.starts_with("attributes ") {
            rest.push(l.to_string());
        } else if l.starts_with("source_filename") {
            // (named for each function)
            header.push("source_filename".to_string());
        } else if !l.starts_with("; ModuleID") {
            header.push(l.to_string());
        }
    }
    let sym_re = regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)");
    let refs: Vec<HashMap<String, u32>> = entities
        .iter()
        .map(|(_, t)| {
            let mut r: HashMap<String, u32> = HashMap::new();
            for c in sym_re.captures_iter(t) {
                *r.entry(c[1].to_string()).or_default() += 1;
            }
            r
        })
        .collect();
    let mut by_sym: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (sym, _)) in entities.iter().enumerate() {
        if let Some(sym) = sym {
            by_sym.entry(sym.clone()).or_default().push(i);
        }
    }
    let (mut node_ids, mut node_syms, mut referrers) = (Vec::new(), Vec::new(), HashMap::<String, Vec<usize>>::new());
    for (k, l) in rest.iter().filter(|l| l.starts_with('!')).enumerate() {
        let id = l.split(' ').next().unwrap_or("").to_string();
        node_syms.push(sym_re.captures_iter(l).map(|c| c[1].to_string()).collect());
        for x in regex!(r"![0-9]+").find_iter(&l[id.len()..]) {
            referrers.entry(x.as_str().to_string()).or_default().push(k);
        }
        node_ids.push(id);
    }
    Split { header, entities, refs, by_sym, named, rest, m: Module::parse(ir), node_ids, node_syms, referrers }
    }

    pub fn extract(&self, name: &str) -> String {
    let (entities, named, rest, m) = (&self.entities, &self.named, &self.rest, &self.m);
    let header: Vec<String> = self.header.iter().map(|l| if l == "source_filename" { format!("source_filename = \"{}\"", name.trim_matches('"')) } else { l.clone() }).collect();
    // the stage list naming this function alone; no source file; Xcode's order
    let mut keep_named = Vec::new();
    for key in ["llvm.module.flags", "llvm.ident", "air.version", "air.language_version", "air.compile_options"] {
        keep_named.extend(named.iter().filter(|l| l.starts_with(&format!("!{key} ="))).cloned());
    }
    for stage in ["kernel", "vertex", "fragment"] {
        for r in m.named.get(&format!("air.{stage}")).into_iter().flatten() {
            if regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)").captures(m.node(r)).map(|c| c[1] == *name).unwrap_or(false) {
                keep_named.push(format!("!air.{stage} = !{{{r}}}"));
            }
        }
    }
    for l in named {
        let key = l.split(' ').next().unwrap_or("");
        if !keep_named.iter().any(|k| k.split(' ').next() == Some(key)) && !regex!(r"^!(air\.(kernel|vertex|fragment|source_file_name|version|language_version|compile_options)|llvm\.(module\.flags|ident)) ").is_match(l) {
            keep_named.push(l.clone());
        }
    }
    // other entry points go, then whatever nothing kept refers to
    let entries: Vec<String> = ["kernel", "vertex", "fragment"].iter().flat_map(|st| m.named.get(&format!("air.{st}")).cloned().unwrap_or_default()).filter_map(|r| regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)").captures(m.node(&r)).map(|c| c[1].to_string())).collect();
    let entries: std::collections::HashSet<&str> = entries.iter().map(String::as_str).collect();
    let mut kept: Vec<bool> = entities.iter().map(|(sym, _)| sym.as_deref().map(|s| s == name || !entries.contains(s)).unwrap_or(true)).collect();
    // what the code kept refers to (metadata naming a global doesn't keep it): an entity goes when
    // only it refers to itself among those kept; each removal recounts what it referred to
    let mut count: HashMap<&str, u32> = HashMap::new();
    for (i, r) in self.refs.iter().enumerate() {
        if kept[i] {
            for (s, c) in r {
                *count.entry(s.as_str()).or_default() += c;
            }
        }
    }
    let mut work: Vec<usize> = (0..entities.len()).rev().collect();
    while let Some(i) = work.pop() {
        let (Some(sym), t) = (&entities[i].0, &entities[i].1) else { continue };
        // llvm.global_ctors runs the function constants' initialisers: nothing refers to it
        // (an intrinsic's declaration, though, goes when nothing calls it)
        let declaration = t.starts_with("declare ") || t.contains("\ndeclare ");
        if !kept[i] || sym == name || (sym.starts_with("llvm.") && !declaration) {
            continue;
        }
        let own = self.refs[i].get(sym).copied().unwrap_or(0);
        if count.get(sym.as_str()).copied().unwrap_or(0) <= own {
            kept[i] = false;
            for (s, c) in &self.refs[i] {
                if let Some(n) = count.get_mut(s.as_str()) {
                    *n -= c;
                }
                work.extend(self.by_sym.get(s).into_iter().flatten().copied().filter(|&j| j != i && kept[j]));
            }
        }
    }
    // named metadata keeps the entries whose globals the code kept (a sampler it uses), and goes if none
    let globals_kept: std::collections::HashSet<&str> = entities.iter().zip(&kept).filter(|(e, k)| **k && e.0.is_some()).map(|(e, _)| e.0.as_deref().unwrap()).collect();
    let names_kept = |r: &str| -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![r.to_string()];
        while let Some(r) = todo.pop() {
            if !seen.insert(r.clone()) {
                continue;
            }
            let n = m.node(&r);
            if regex!(r"@([-\w.$]+)").captures_iter(n).any(|c| !globals_kept.contains(&c[1])) {
                return false;
            }
            todo.extend(regex!(r"![0-9]+").find_iter(n).map(|x| x.as_str().to_string()));
        }
        true
    };
    let keep_named: Vec<String> = keep_named
        .into_iter()
        .filter_map(|l| {
            let c = regex!(r"^(![\w.]+) = !\{(.*)\}$").captures(&l)?;
            let refs: Vec<&str> = regex!(r"![0-9]+").find_iter(&c[2]).map(|x| x.as_str()).filter(|r| names_kept(r)).collect();
            (!refs.is_empty() || c[2].is_empty()).then(|| format!("{} = !{{{}}}", &c[1], refs.join(", ")))
        })
        .collect();
    let mut out = header.join("\n") + "\n\n";
    // metallib declares what the function calls in reverse order of first use
    let body: String = entities.iter().zip(&kept).filter(|(e, k)| **k && e.1.starts_with("define") || **k && e.1.contains("\ndefine ")).map(|(e, _)| e.1.as_str()).collect();
    let first_use = |sym: &str| body.find(&format!("@{sym}(")).unwrap_or(usize::MAX);
    let mut decls: Vec<&(Option<String>, String)> = entities.iter().zip(&kept).filter(|(e, k)| **k && e.1.lines().any(|l| l.starts_with("declare "))).map(|(e, _)| e).collect();
    decls.sort_by_key(|e| std::cmp::Reverse(first_use(e.0.as_deref().unwrap_or(""))));
    // functions: static initialisers (function constants), then the rest in order
    let defines: Vec<&String> = entities.iter().zip(&kept).filter(|(e, k)| **k && e.1.lines().any(|l| l.starts_with("define "))).map(|(e, _)| &e.1).collect();
    let (init, other): (Vec<&String>, Vec<&String>) = defines.iter().partition(|t| t.contains("section \"air.static_init\""));
    let functions: Vec<&String> = init.into_iter().chain(other).collect();
    // globals: as metallib moves them (the unreferenced, as llvm.global_ctors, first)
    let globals: Vec<&(Option<String>, String)> = entities.iter().zip(&kept).filter(|(e, k)| **k && e.1.starts_with('@')).map(|(e, _)| e).collect();
    // metallib materialises the function first, then the static initialisers
    let text: String = functions.iter().filter(|t| !t.contains("section \"air.static_init\"")).chain(functions.iter().filter(|t| t.contains("section \"air.static_init\""))).map(|t| t.as_str()).collect();
    // each reference moves a global to the front: in reverse order of last use
    let refs: Vec<&str> = regex!(r"@([-\w.$]+)").find_iter(&text).map(|m| &m.as_str()[1..]).collect();
    let found = |g: &str| refs.iter().rposition(|r| *r == g).unwrap_or(usize::MAX);
    let mut globals = globals;
    globals.sort_by_key(|g| std::cmp::Reverse(found(g.0.as_deref().unwrap_or(""))));
    // the arguments' predicates (which the descriptors name) first, in order: probe q58, 2026-12-21
    let pred = |g: &&(Option<String>, String)| g.0.as_deref().and_then(|n| n.strip_prefix("__metal_implicit_fc_pred_")).and_then(|k| k.parse::<u32>().ok());
    globals.sort_by_key(|g| pred(g).map_or((1, 0), |k| (0, k)));
    for (_, t) in globals {
        // metallib internalises the function constants' initialisers
        out += &t.replace("linkonce_odr hidden local_unnamed_addr ", "internal unnamed_addr ").replace("linkonce_odr hidden ", "internal ");
        out += "\n";
    }
    // what only the static initialisers call follows them; the rest follows the function
    let init_text: String = functions.iter().filter(|t| t.contains("section \"air.static_init\"")).map(|t| t.as_str()).collect();
    let other_text: String = functions.iter().filter(|t| !t.contains("section \"air.static_init\"")).map(|t| t.as_str()).collect();
    let only_init = |d: &&(Option<String>, String)| {
        let call = format!("@{}(", d.0.as_deref().unwrap_or(""));
        init_text.contains(&call) && !other_text.contains(&call)
    };
    let (init_decls, decls): (Vec<_>, Vec<_>) = decls.into_iter().partition(only_init);
    for t in functions.iter().filter(|t| t.contains("section \"air.static_init\"")) {
        out += t;
        out += "\n";
    }
    for (_, d) in &init_decls {
        out += d;
        out += "\n";
    }
    // the rest as metallib walks them from the function: each, then what it refers to, the last
    // used first (a stack, in order of last use), each before what it refers to in turn
    let items: Vec<(&str, &str)> = functions
        .iter()
        .filter(|t| !t.contains("section \"air.static_init\""))
        .filter_map(|t| regex!(r"(?m)^define [^@\n]*@([-\w.$]+|\x22[^\x22]*\x22)\(").captures(t).map(|c| (c.get(1).unwrap().as_str(), t.as_str())))
        .chain(decls.iter().map(|d| (d.0.as_deref().unwrap_or(""), d.1.as_str())))
        .collect();
    let mut order: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = items.iter().position(|(n, _)| unquote(n) == unquote(name)).into_iter().collect();
    while let Some(i) = stack.pop() {
        if order.contains(&i) {
            continue;
        }
        order.push(i);
        let mut refs: Vec<usize> = Vec::new();
        for m in regex!(r"@([-\w.$]+|\x22[^\x22]*\x22)\(").captures_iter(items[i].1) {
            if let Some(j) = items.iter().position(|(n, _)| *n == &m[1]) {
                if j != i {
                    refs.retain(|r| *r != j);
                    refs.push(j);
                }
            }
        }
        stack.extend(refs);
    }
    order.extend((0..items.len()).filter(|i| !order.contains(i)).collect::<Vec<_>>());
    // metallib internalises the functions it calls (fastcc, unnamed_addr), and so the calls
    let callees: Vec<&str> = items.iter().filter(|(n, t)| t.lines().any(|l| l.starts_with("define ")) && unquote(n) != unquote(name)).map(|(n, _)| *n).collect();
    let internal = |t: &str| -> String {
        let t = regex!(r"(?m)^define (?:(?:dso_local|linkonce_odr|weak_odr|hidden|internal) )*(.*?@([-\w.$]+|\x22[^\x22]*\x22)\(.*)$").replace(t, |c: &regex::Captures| {
            // (one already internal is fastcc already, GlobalOpt's)
            if callees.contains(&&c[2]) { format!("define internal fastcc {}", c[1].trim_start_matches("fastcc ").replacen(" local_unnamed_addr ", " unnamed_addr ", 1)) } else { c[0].to_string() }
        });
        regex!(r"(\bcall (?:(?:fast|nnan|ninf|nsz|arcp|contract|afn|reassoc) )*)([^@\n]*@([-\w.$]+|\x22[^\x22]*\x22)\()")
            .replace_all(&t, |c: &regex::Captures| if callees.contains(&&c[3]) { format!("{}fastcc {}", &c[1], c[2].trim_start_matches("fastcc ")) } else { c[0].to_string() })
            .to_string()
    };
    for i in order {
        out += &internal(items[i].1);
        out += "\n";
    }
    out += &rest.iter().filter(|l| l.starts_with("attributes ")).cloned().collect::<Vec<_>>().join("\n");
    out += "\n\n";
    out += &keep_named.join("\n");
    out += "\n\n";
    // numbered metadata naming what went (another entry point's descriptor), and what refers to that
    let gone: std::collections::HashSet<&str> = entities.iter().zip(&kept).filter(|(e, k)| !**k && e.0.is_some()).map(|(e, _)| e.0.as_deref().unwrap()).collect();
    let mut dropped = vec![false; self.node_ids.len()];
    let mut work: Vec<usize> = (0..self.node_ids.len()).filter(|&k| self.node_syms[k].iter().any(|s| gone.contains(s.as_str()))).collect();
    for &k in &work {
        dropped[k] = true;
    }
    while let Some(k) = work.pop() {
        for &j in self.referrers.get(&self.node_ids[k]).into_iter().flatten() {
            if !dropped[j] {
                dropped[j] = true;
                work.push(j);
            }
        }
    }
    let nodes: Vec<&String> = rest.iter().filter(|l| l.starts_with('!')).zip(&dropped).filter(|(_, d)| !**d).map(|(l, _)| l).collect();
    // metallib marks each function constant the function keeps as used
    let fc: Vec<String> = keep_named.iter().filter(|l| l.starts_with("!air.function_constants ")).flat_map(|l| regex!(r"![0-9]+").find_iter(l).map(|x| x.as_str().to_string()).collect::<Vec<_>>()).collect();
    let nodes: Vec<String> = nodes
        .iter()
        .map(|l| match l.split_once(" = ") {
            Some((id, n)) if fc.iter().any(|f| f == id) => format!("{id} = {}, i1 true}}", n.trim_end_matches('}')),
            _ => l.to_string(),
        })
        .collect();
    out += &nodes.join("\n");
    merge_isomorphic_types(&(out + "\n"))
    }
}

/// A named struct type identical to an earlier one whose name is the same but for its number
/// (`%"struct.mlx::steel::MMATile.60"` beside `.59`, both `{ [4 x <2 x float>] }`) is that type in a
/// function's module, as metallib builds the module (the way LLVM's IR linker maps a type to an
/// isomorphic one with its name's prefix): MLX's fp_quantized kernels' BlockMMA.
fn merge_isomorphic_types(ir: &str) -> String {
    let def = regex!(r#"(?m)^(%(?:"[^"]+"|[-\w.$]+)) = type (.*)$"#);
    let base = |t: &str| -> String {
        let t = t.trim_end_matches('"');
        regex!(r"\.\d+$").replace(t, "").to_string()
    };
    let mut text = ir.to_string();
    loop {
        let defs: Vec<(String, String)> = def.captures_iter(&text).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        let mut kept: Vec<(String, String)> = Vec::new();
        let mut rename: Option<(String, String)> = None;
        for (name, body) in &defs {
            if let Some((k, _)) = kept.iter().find(|(k, b)| base(k) == base(name) && b == body) {
                rename = Some((name.clone(), k.clone()));
                break;
            }
            kept.push((name.clone(), body.clone()));
        }
        let Some((from, to)) = rename else { return text };
        // the definition goes, and every use is the kept type (the whole name: `.6` isn't `.60`'s start)
        text = Regex::new(&format!(r"(?m)^{} = type .*\n", regex::escape(&from))).unwrap().replace(&text, "").to_string();
        text = Regex::new(&format!(r"{}([^-\w.$]|$)", regex::escape(&from))).unwrap().replace_all(&text, |c: &Captures| format!("{to}{}", &c[1])).to_string();
    }
}

#[cfg(test)]
mod type_merge_tests {
    use super::merge_isomorphic_types;

    #[test]
    fn isomorphic_types_with_one_name_are_one_type() {
        let ir = "%\"struct.T.58\" = type { %\"struct.M.59\", %\"struct.M.60\" }\n%\"struct.M.59\" = type { [4 x float] }\n%\"struct.M.60\" = type { [4 x float] }\n%\"struct.M.6\" = type { [2 x float] }\n%struct.N.1 = type { i32 }\n%struct.N.2 = type { i64 }\ndefine void @f(%\"struct.M.60\"* %p, %\"struct.M.6\"* %q) {\n  ret void\n}\n";
        let out = merge_isomorphic_types(ir);
        assert!(out.contains("%\"struct.T.58\" = type { %\"struct.M.59\", %\"struct.M.59\" }"), "{out}");
        assert!(!out.contains("struct.M.60"), "{out}");
        assert!(out.contains("define void @f(%\"struct.M.59\"* %p, %\"struct.M.6\"* %q)") && out.contains("%struct.N.2 = type { i64 }"), "{out}");
    }
}

/// `ir`: each module's text (llvm-dis); `assemble`: one function's module text -> its bitcode.
/// `library`: the library module's text for a target (driver::compile_library), for the
/// `___metal_*` functions a module declares; None links without bodies.
pub fn link(modules: &[String], assemble: &dyn Fn(&str) -> Result<Vec<u8>, String>, library: Option<&dyn Fn(&Target) -> Result<String, String>>) -> Result<Vec<u8>, String> {
    let mut lib = Library { header: [0; 6], modules: Vec::new(), functions: Vec::new() };
    let mut libraries: HashMap<String, String> = HashMap::new();
    for (mi, ir) in modules.iter().enumerate() {
        let triple = regex!(r#"target triple = "([^"]*)""#).captures(ir).ok_or("a module without a target triple")?[1].to_string();
        let target = Target::from_triple(&triple)?;
        let with_bodies: String;
        let ir: &str = match library {
            Some(lib_for) if regex!(r"(?m)^declare [^\n]*@___metal_").is_match(ir) => {
                if !libraries.contains_key(&triple) {
                    libraries.insert(triple.clone(), lib_for(&target)?);
                }
                with_bodies = with_library(ir, &libraries[&triple]);
                &with_bodies
            }
            _ => ir,
        };
        if mi == 0 {
            lib.header = target.header();
        }
        let (air, lang) = target.versions();
        let m = Module::parse(ir);
        let split = Split::new(ir);
        // files in order; within one, kernels, then vertex, then fragment functions (as Xcode orders them)
        for (stage, kind) in [("kernel", 2u8), ("vertex", 0), ("fragment", 1)] {
            for r in m.named.get(&format!("air.{stage}")).into_iter().flatten() {
                let items = m.items(r);
                // `@f`, or `@"ns::f"` for one in a namespace (its name in the metallib is ns::f)
                let name = regex!(r#"@"?([\w.:]+)"?"#).captures(items.first().map(String::as_str).unwrap_or("")).map(|c| c[1].to_string()).ok_or("a stage function without a name")?;
                let descs = items.get(2).map(|d| m.items(d)).unwrap_or_default();
                // each function gets a module of its own
                let sym = if name.contains("::") { format!("\"{name}\"") } else { name.clone() };
                lib.modules.push(wrap(&assemble(&split.extract(&sym))?));
                lib.functions.push(Function { name: name.clone(), kind, module: lib.modules.len() - 1, air, lang, public: public(ir, &m, &sym, stage, &descs) });
            }
        }
    }
    Ok(lib.write())
}

/// `ir` with a body for each `___metal_*` function it declares, from the library module
/// `lib` (and the library functions and intrinsics those bodies need): an internal
/// fastcc function with unnamed_addr and the attribute nounwind, called fastcc, after the
/// entry point (the shape Xcode's metallib modules have; the bodies are ours, from the
/// specifications, and may differ from Xcode's).
pub fn with_library(ir: &str, lib: &str) -> String {
    let declared: Vec<String> = regex!(r"(?m)^declare [^\n]*@(___metal_\w+)\(").captures_iter(ir).map(|c| c[1].to_string()).collect();
    if declared.is_empty() {
        return ir.to_string();
    }
    // the library's attribute groups and declares, by id and name
    let lib_groups: HashMap<String, String> = regex!(r"(?m)^attributes #(\d+) = \{ (.*) \}$").captures_iter(lib).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    let lib_declares: HashMap<String, String> = regex!(r"(?m)^((?:; Function Attrs: [^\n]*\n)?declare [^\n]*@([\w.$]+)\([^\n]*)$").captures_iter(lib).map(|c| (c[2].to_string(), c[1].to_string())).collect();
    // the functions to bring: the declared ones and, transitively, the library functions they call
    let mut wanted: Vec<String> = declared.clone();
    let mut bodies: Vec<(String, String)> = Vec::new(); // (name, text of the define with its attrs comment)
    let mut i = 0;
    while i < wanted.len() {
        let name = wanted[i].clone();
        i += 1;
        let Some(m) = Regex::new(&format!(r"(?m)^(?:; Function Attrs: [^\n]*\n)?define [^\n]*@{}\([^\n]*\{{\n", regex::escape(&name))).unwrap().find(lib) else { continue };
        let end = lib[m.end()..].find("\n}\n").map(|e| m.end() + e + 3).unwrap_or(lib.len());
        let text = lib[m.start()..end].to_string();
        for c in regex!(r"\bcall [^\n]*@(___metal_\w+)\(").captures_iter(&text) {
            if !wanted.contains(&c[1].to_string()) {
                wanted.push(c[1].to_string());
            }
        }
        bodies.push((name, text));
    }
    if bodies.is_empty() {
        return ir.to_string();
    }
    let mut out = ir.to_string();
    // fresh attribute group ids
    let next = std::cell::Cell::new(regex!(r"(?m)^attributes #(\d+) = ").captures_iter(&out).filter_map(|c| c[1].parse::<usize>().ok()).max().map_or(0, |n| n + 1));
    let mut mapped: HashMap<String, usize> = HashMap::new();
    let mut added_groups = String::new();
    let map_group = |id: &str, mapped: &mut HashMap<String, usize>, added: &mut String| -> usize {
        if let Some(&n) = mapped.get(id) {
            return n;
        }
        let n = next.get();
        next.set(n + 1);
        mapped.insert(id.to_string(), n);
        added.push_str(&format!("attributes #{n} = {{ {} }}\n", lib_groups.get(id).map(String::as_str).unwrap_or("nounwind")));
        n
    };
    // the library function's own attributes: nounwind and clang's defaults, with its vector
    // width (the shape of Xcode's: the attributes are the measurement, the body ours)
    let body_group = |width: &str, mapped: &mut HashMap<String, usize>, added: &mut String| -> usize {
        let key = format!("__lib_body_{width}");
        if let Some(&n) = mapped.get(&key) {
            return n;
        }
        let n = next.get();
        next.set(n + 1);
        mapped.insert(key, n);
        added.push_str(&format!("attributes #{n} = {{ nounwind \"frame-pointer\"=\"all\" \"min-legal-vector-width\"=\"{width}\" \"no-trapping-math\"=\"true\" \"stack-protector-buffer-size\"=\"8\" }}\n"));
        n
    };
    let call_group = map_group("__lib_call", &mut mapped, &mut added_groups);
    let mut spliced = String::new();
    let mut declares_needed: Vec<String> = Vec::new();
    for (name, text) in &bodies {
        let mut t = String::new();
        for line in text.lines() {
            if line.starts_with("; Function Attrs:") {
                t.push_str("; Function Attrs: nounwind\n");
            } else if line.starts_with("define ") {
                let width = regex!(r" #(\d+) \{$").captures(line).and_then(|c| lib_groups.get(&c[1])).and_then(|a| regex!(r#""min-legal-vector-width"="(\d+)""#).captures(a).map(|c| c[1].to_string())).unwrap_or("0".into());
                let group = body_group(&width, &mut mapped, &mut added_groups);
                let l = regex!(r"^define (?:\w+ )*?((?:<\d+ x \w+>|[\w.]+) @)").replace(line, "define internal fastcc $1");
                let l = l.replace(" local_unnamed_addr", "").replace(" unnamed_addr", "");
                // the parameters carry no noundef or writeonly
                let l = l.replace(" noundef", "").replace(" writeonly", "");
                let l = regex!(r"\) #\d+ \{$").replace(&l, format!(") unnamed_addr #{group} {{"));
                t.push_str(&l);
                t.push('\n');
            } else {
                // metadata stays behind (its nodes are the library module's); call-site attribute groups are mapped
                let l = regex!(r", ![\w.]+ ![0-9]+").replace_all(line, "");
                let lib_call = regex!(r"\bcall (fast )?((?:<\d+ x \w+>|[\w.]+) @___metal_)").is_match(&l);
                let l = regex!(r"\bcall (fast )?((?:<\d+ x \w+>|[\w.]+) @___metal_)").replace_all(&l, "call ${1}fastcc $2");
                let l = if lib_call { regex!(r" #(\d+)$").replace(&l, format!(" #{call_group}")).to_string() } else { regex!(r" #(\d+)$").replace(&l, |c: &Captures| format!(" #{}", map_group(&c[1], &mut mapped, &mut added_groups))).to_string() };
                t.push_str(&l);
                t.push('\n');
            }
        }
        for c in regex!(r"\bcall [^\n]*@((?:air|llvm)\.[\w.]+)\(").captures_iter(text) {
            let d = c[1].to_string();
            if !declares_needed.contains(&d) && !Regex::new(&format!(r"(?m)^declare [^\n]*@{}\(", regex::escape(&d))).unwrap().is_match(&out) {
                declares_needed.push(d);
            }
        }
        spliced.push_str(&t);
        spliced.push('\n');
        // the declaration goes
        out = Regex::new(&format!(r"(?m)^(?:; Function Attrs: [^\n]*\n)?declare [^\n]*@{}\([^\n]*\n\n?", regex::escape(name))).unwrap().replace(&out, "").to_string();
    }
    // the intrinsics the bodies call that the module lacks, after the bodies
    for d in &declares_needed {
        if let Some(decl) = lib_declares.get(d) {
            let l = regex!(r" #(\d+)$").replace(decl, |c: &Captures| format!(" #{}", map_group(&c[1], &mut mapped, &mut added_groups)));
            spliced.push_str(&l);
            spliced.push_str("\n\n");
        }
    }
    // call sites in the module: fastcc, and nounwind alone
    out = regex!(r"\bcall (fast )?((?:<\d+ x \w+>|[\w.]+) @___metal_[^\n]*\)) #\d+$").replace_all(&out, format!("call ${{1}}fastcc $2 #{call_group}").as_str()).to_string();
    out = regex!(r"(?m)\bcall (fast )?((?:<\d+ x \w+>|[\w.]+) @___metal_[^\n]*\)) #\d+$").replace_all(&out, format!("call ${{1}}fastcc $2 #{call_group}").as_str()).to_string();
    // after the entry point's define (the first define)
    let at = regex!(r"(?m)^define ").find(&out).and_then(|m| out[m.start()..].find("\n}\n").map(|e| m.start() + e + 3)).unwrap_or(out.len());
    let at = if out[at..].starts_with('\n') { at + 1 } else { at };
    out.insert_str(at, &spliced);
    // the attribute groups, after the module's
    let groups_end = regex!(r"(?m)^attributes #\d+ = [^\n]*\n").find_iter(&out).last().map(|m| m.end()).unwrap_or(out.len());
    out.insert_str(groups_end, &added_groups);
    out
}

#[cfg(test)]
mod predicate_tests {
    use super::predicate_inits;

    #[test]
    fn a_predicate_is_set_from_the_constants_its_value_is_computed_from() {
        // probe q58: `use_mode = mode > 1`, and a constant only an argument is bound on
        let ir = "define internal void @_GLOBAL__sub_I_q() #0 section \"air.static_init\" {\n  %1 = load i8, i8 addrspace(2)* @_Z1a.MTL_FC_INIT_0_b, align 1\n  store i8 %1, i8 addrspace(2)* @_ZL1a, align 1\n  %2 = load i32, i32 addrspace(2)* @_Z4mode.MTL_FC_INIT_3_i, align 4\n  %3 = icmp sgt i32 %2, 1\n  %4 = zext i1 %3 to i8\n  %5 = tail call i8 @air.normalize_function_constant_predicate.i8(i8 %1)\n  store i8 %5, i8 addrspace(2)* @__metal_implicit_fc_pred_0, align 1\n  %6 = tail call i8 @air.normalize_function_constant_predicate.i8(i8 %4)\n  store i8 %6, i8 addrspace(2)* @__metal_implicit_fc_pred_1, align 1\n  ret void\n}\n";
        let one = |p: &str| {
            let mut v: Vec<String> = predicate_inits(ir, &[p.to_string()].into_iter().collect()).into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(one("__metal_implicit_fc_pred_0"), vec!["_Z1a.MTL_FC_INIT_0_b"]);
        assert_eq!(one("__metal_implicit_fc_pred_1"), vec!["_Z4mode.MTL_FC_INIT_3_i"]);
        assert!(predicate_inits(ir, &Default::default()).is_empty());
    }
}
