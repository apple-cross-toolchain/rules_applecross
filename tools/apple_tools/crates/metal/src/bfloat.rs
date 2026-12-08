//! bfloat. The stdlib spells MSL's `bfloat` as clang's `__fp16`, a 16-bit type clang 15
//! accepts on spir64 where it has no `__bf16`: in the IR both it and `half` (`_Float16`)
//! are `half`, but the front end marks the kind explicitly — every access carries the
//! TBAA type "__fp16" (half's is "_Float16"), and a mangled parameter spells it `Dh`
//! (half `DF16_`). This pass takes those marks as roots, joins the kinds of values along
//! SSA uses (a load and its pointer, a store's value and pointer, a GEP and its base, the
//! operands and result of arithmetic, phis, selects, vector shuffles, a call's arguments
//! and the callee's parameters, a return and the call's result), and fails the compile
//! for a half-typed value whose kind it can't prove or that is proven both. The bfloat
//! values are then lowered to LLVM's `bfloat` type the way Xcode's output has them
//! (probes5 of 2026-12-08): types, loads and stores, arithmetic (`fadd fast bfloat`),
//! `fpext`/`fptrunc` for scalar float conversions, `air.convert.*bf16*` calls for vector
//! and half or integer conversions, constants re-encoded (`0xR…`, the float's top 16
//! bits), the TBAA type renamed "bfloat". Nothing is inferred from instruction shapes.

use crate::text::{functions, split_args};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Half,
    Bf,
}

struct Sets {
    index: HashMap<String, usize>,
    parent: Vec<usize>,
    kind: Vec<Option<Kind>>,
    names: Vec<String>,
}

impl Sets {
    fn new() -> Self {
        Sets { index: HashMap::new(), parent: Vec::new(), kind: Vec::new(), names: Vec::new() }
    }
    fn slot(&mut self, key: &str) -> usize {
        if let Some(&i) = self.index.get(key) {
            return i;
        }
        let i = self.parent.len();
        self.index.insert(key.to_string(), i);
        self.parent.push(i);
        self.kind.push(None);
        self.names.push(key.to_string());
        i
    }
    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }
    fn unite(&mut self, a: &str, b: &str) -> Result<(), String> {
        let (a, b) = (self.slot(a), self.slot(b));
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return Ok(());
        }
        let k = match (self.kind[ra], self.kind[rb]) {
            (Some(x), Some(y)) if x != y => return Err(format!("bfloat: {} is {:?} but {} is {:?}", self.names[a], x, self.names[b], y)),
            (x, y) => x.or(y),
        };
        self.parent[rb] = ra;
        self.kind[ra] = k;
        Ok(())
    }
    fn mark(&mut self, key: &str, k: Kind) -> Result<(), String> {
        let i = self.slot(key);
        let r = self.find(i);
        match self.kind[r] {
            Some(x) if x != k => Err(format!("bfloat: {} is {:?} but is marked {:?}", self.names[i], x, k)),
            _ => {
                self.kind[r] = Some(k);
                Ok(())
            }
        }
    }
    fn kind_of(&mut self, key: &str) -> Option<Kind> {
        let i = *self.index.get(key)?;
        let r = self.find(i);
        self.kind[r]
    }
}

/// A type that holds halves: `half`, `<n x half>`, `[n x half]`, and pointers to them.
fn halfish(t: &str) -> bool {
    regex!(r"^(?:<\d+ x half>|\[\d+ x half\]|half)(?: addrspace\(\d+\))?\**$").is_match(t.trim())
}

/// A line without its parameter attributes (`noundef`, `nonnull`, …), for reading types and values.
fn clean(line: &str) -> String {
    let mut l = line.to_string();
    loop {
        let n = regex!(r" (?:noundef|nonnull|nocapture|readonly|writeonly|readnone|signext|zeroext|inreg|returned|noalias|immarg|dereferenceable(?:_or_null)?\(\d+\)|align \d+) ").replace_all(&l, " ").to_string();
        if n == l {
            return n;
        }
        l = n;
    }
}

/// `(type, value)` operand pairs of an instruction line.
fn pairs(line: &str) -> Vec<(String, String)> {
    let line = clean(line);
    regex!(r"((?:<\d+ x half>|\[\d+ x half\]|half)(?: addrspace\(\d+\))?\**)\s+(%[\w.]+|0xH[0-9A-Fa-f]{4}|<[^<>]*>|zeroinitializer|undef|poison)")
        .captures_iter(&line)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect()
}

fn lhs(line: &str) -> Option<&str> {
    regex!(r"^\s*(%[\w.]+) = ").captures(line).map(|c| c.get(1).unwrap().as_str())
}

/// The kind a demangled C++ type names, read exactly: clang mangles our `__fp16` (bfloat)
/// as `Dh`, which llvm-cxxfilt prints `half`, and `_Float16` (half) as `DF16_`, printed
/// `_Float16`. Qualifiers, address spaces and pointer or reference markers aside, the
/// type must be one of those alone or its vector (`half vector[4]`); anything else (a
/// class, a template, a function) has no kind here.
fn type_kind(t: &str) -> Option<Kind> {
    let mut t = t.trim().to_string();
    loop {
        let n = regex!(r"(?:^|\s)(?:const|volatile|AS\d+)(?:\s|$)|[*&]+\s*$").replace_all(&t, " ").trim().to_string();
        if n == t {
            break;
        }
        t = n;
    }
    match regex!(r"^(half|_Float16)(?: vector\[\d+\])?$").captures(&t).map(|c| c[1].to_string()).as_deref() {
        Some("half") => Some(Kind::Bf),
        Some("_Float16") => Some(Kind::Half),
        _ => None,
    }
}

/// A function's (return kind, parameter kinds) from its demangled name
/// (`half twice<half>(half)`): the return type is printed only for a template
/// function. None where the name doesn't read so (the kinds then stay unproven).
fn signature_kinds(demangled: &str) -> Option<(Option<Kind>, Vec<Option<Kind>>)> {
    let d = demangled.trim();
    let d = d.strip_suffix(" const").unwrap_or(d);
    if !d.ends_with(')') {
        return None;
    }
    // the parameter list: the parenthesised group the name ends with
    let b = d.as_bytes();
    let (mut i, mut depth) = (b.len(), 0i32);
    while i > 0 {
        i -= 1;
        match b[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let params_text = &d[i + 1..d.len() - 1];
    let params: Vec<Option<Kind>> = if params_text.trim().is_empty() || params_text.trim() == "void" { Vec::new() } else { top_level_split(params_text, ',').iter().map(|p| type_kind(p)).collect() };
    // before it: [return type ' '] name; the name is the last top-level space-separated token
    let head = &d[..i];
    let tokens = top_level_split(head, ' ');
    let name = tokens.last()?.trim();
    let ret = if name.ends_with('>') && tokens.len() > 1 && !head.contains("operator") { type_kind(&tokens[..tokens.len() - 1].join(" ")) } else { None };
    Some((ret, params))
}

/// `s` split at `sep` outside <>, (), [].
fn top_level_split(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut cur) = (0i32, String::new());
    for ch in s.chars() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            _ => {}
        }
        if ch == sep && depth == 0 {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// A half's bits as a bfloat's (the float's top 16 bits, rounded to nearest even).
fn half_to_bf16(h: u16) -> u16 {
    let sign = (h >> 15) as u32;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x3ff) as u32;
    let f: u32 = if exp == 0x1f {
        (sign << 31) | 0x7f80_0000 | (frac << 13)
    } else if exp == 0 {
        if frac == 0 {
            sign << 31
        } else {
            // subnormal half: normalise
            let mut e: i32 = -14;
            let mut m = frac;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x3ff;
            (sign << 31) | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else {
        (sign << 31) | ((exp + 112) << 23) | (frac << 13)
    };
    // round to nearest even to 16 bits (a NaN keeps its payload bits)
    if (f & 0x7f80_0000) == 0x7f80_0000 && (f & 0x007f_ffff) != 0 {
        return ((f >> 16) | 0x40) as u16;
    }
    let lsb = (f >> 16) & 1;
    ((f + 0x7fff + lsb) >> 16) as u16
}

fn reencode(line: &str) -> String {
    regex!(r"0xH([0-9A-Fa-f]{4})").replace_all(line, |c: &regex::Captures| format!("0xR{:04X}", half_to_bf16(u16::from_str_radix(&c[1], 16).unwrap()))).to_string()
}

fn bf_type(t: &str) -> String {
    t.replace("half", "bfloat")
}

/// `n`-wide suffix of a type for the air.convert names: half → f16/bf16, float → f32, i32 → i32.
fn conv_suffix(t: &str, bf: bool) -> Option<String> {
    let (n, e) = match regex!(r"^<(\d+) x (\w+)>$").captures(t.trim()) {
        Some(c) => (Some(c[1].to_string()), c[2].to_string()),
        None => (None, t.trim().to_string()),
    };
    let e = match e.as_str() {
        "half" => if bf { "bf16" } else { "f16" }.to_string(),
        "float" => "f32".to_string(),
        "bfloat" => "bf16".to_string(),
        i if regex!(r"^i\d+$").is_match(i) => i.to_string(),
        _ => return None,
    };
    Some(n.map(|n| format!("v{n}{e}")).unwrap_or(e))
}

/// `demangle`: mangled names -> their demangled forms, in order (llvm-cxxfilt).
pub fn lower(ir: &str, demangle: &dyn Fn(&[String]) -> Result<Vec<String>, String>) -> Result<String, String> {
    if !ir.contains("!\"__fp16\"") && !regex!(r"(?m)^define [^\n]*@_Z[^\n]*Dh").is_match(ir) {
        return Ok(ir.to_string());
    }
    // TBAA: the scalar nodes naming the kinds, and the access tags that reach them
    let mut scalar: HashMap<String, Kind> = HashMap::new();
    for c in regex!(r#"(?m)^(![0-9]+) = !\{!"([^"]+)", ![0-9]+, i64 0\}$"#).captures_iter(ir) {
        match &c[2] {
            "__fp16" => scalar.insert(c[1].to_string(), Kind::Bf),
            "_Float16" => scalar.insert(c[1].to_string(), Kind::Half),
            _ => None,
        };
    }
    let mut tag: HashMap<String, Kind> = HashMap::new();
    for c in regex!(r"(?m)^(![0-9]+) = !\{(![0-9]+), (![0-9]+), i64 \d+\}$").captures_iter(ir) {
        if let Some(k) = scalar.get(&c[3]) {
            tag.insert(c[1].to_string(), *k);
        }
    }
    let mut sets = Sets::new();
    let fns = functions(ir);
    // the functions' names and parameter value names
    let mut params: HashMap<String, Vec<(String, String)>> = HashMap::new(); // fn -> [(type, %name)]
    for &(s, e) in &fns {
        let f = &ir[s..e];
        let head = clean(f.lines().next().unwrap_or(""));
        let Some(c) = regex!(r#"^define [^\n]*@("?[\w.$]+"?)\(([^\n]*)\) [^\n]*\{$"#).captures(&head) else { continue };
        let ps: Vec<(String, String)> = split_args(&c[2])
            .iter()
            .map(|p| {
                let p = p.trim();
                let name = regex!(r"(%[\w.]+)$").captures(p).map(|m| m[1].to_string()).unwrap_or_default();
                let ty = regex!(r"^((?:<\d+ x \w+>|\[\d+ x \w+\]|%[\w.]+|\w+)(?: addrspace\(\d+\))?\**)").captures(p).map(|m| m[1].to_string()).unwrap_or_default();
                (ty, name)
            })
            .collect();
        params.insert(c[1].to_string(), ps);
    }
    // the kinds function signatures name (defined and declared functions alike)
    let mangled: Vec<String> = regex!(r#"(?m)^(?:define|declare) [^\n]*?@"?(_Z[\w.$]+)"?\("#).captures_iter(ir).map(|c| c[1].to_string()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let mut sigs: HashMap<String, (Option<Kind>, Vec<Option<Kind>>)> = HashMap::new();
    if !mangled.is_empty() {
        let demangled = demangle(&mangled)?;
        for (m, d) in mangled.iter().zip(demangled.iter()) {
            if let Some(k) = signature_kinds(d) {
                sigs.insert(m.clone(), k);
            }
        }
    }
    // roots and joins, function by function
    for &(s, e) in &fns {
        let f = &ir[s..e];
        let head = f.lines().next().unwrap_or("");
        let Some(c) = regex!(r#"^define [^\n]*@("?[\w.$]+"?)\("#).captures(head) else { continue };
        let fname = c[1].to_string();
        let key = |v: &str| format!("{fname}::{v}");
        // the parameters and return its signature names
        if let Some((ret, kinds)) = sigs.get(fname.trim_matches('"')) {
            if let Some(ps) = params.get(&fname) {
                for (i, (t, n)) in ps.iter().enumerate() {
                    if halfish(t) {
                        if let Some(Some(k)) = kinds.get(i) {
                            sets.mark(&key(n), *k)?;
                        }
                    }
                }
            }
            if let Some(k) = ret {
                if regex!(r"^define (?:\w+ )*?(?:<\d+ x half>|half) @").is_match(&clean(head)) {
                    sets.mark(&format!("{fname}::ret"), *k)?;
                }
            }
        }
        for raw in f.lines().skip(1) {
            let cleaned = clean(raw);
            let line = cleaned.as_str();
            let l = line.trim();
            if l.is_empty() || l.starts_with(';') || l == "}" || l.ends_with(':') {
                continue;
            }
            let ps = pairs(line);
            let half_values: Vec<String> = ps.iter().filter(|(_, v)| v.starts_with('%')).map(|(_, v)| v.clone()).collect();
            let result = lhs(line).map(str::to_string);
            // a load's or store's TBAA tag marks its value and pointer
            let tagged = regex!(r"!tbaa (![0-9]+)").captures(l).and_then(|c| tag.get(&c[1]).copied());
            if l.starts_with("store ") || regex!(r"^%[\w.]+ = load ").is_match(l) {
                let is_half = regex!(r"^(?:%[\w.]+ = )?(?:load|store) (?:<\d+ x half>|half|\[\d+ x half\])\b").is_match(l) || ps.len() > 0;
                if is_half {
                    let mut all: Vec<String> = half_values.clone();
                    if let Some(r) = &result {
                        all.push(r.clone());
                    }
                    for w in all.windows(2) {
                        sets.unite(&key(&w[0]), &key(&w[1]))?;
                    }
                    if let (Some(k), Some(v)) = (tagged, all.first()) {
                        sets.mark(&key(v), k)?;
                    }
                }
                continue;
            }
            if let Some(c) = regex!(r#"^(%[\w.]+) = getelementptr (?:inbounds )?((?:<\d+ x half>|half|\[\d+ x half\])|%"?[\w.:]+"?), "#).captures(l) {
                let r = c[1].to_string();
                let src_ty = c[2].to_string();
                if src_ty.starts_with('%') {
                    // a struct: the field the constant indices name
                    let args = split_args(&l[l.find(", ").unwrap() + 2..]);
                    if args.len() >= 3 {
                        if let Some(fi) = regex!(r"^i32 (\d+)$").captures(args[2].trim()) {
                            let sname = src_ty.trim_matches(|c| c == '%' || c == '"').to_string();
                            sets.unite(&key(&r), &format!("{sname}#{}", &fi[1]))?;
                        }
                    }
                } else if let Some(base) = half_values.first() {
                    sets.unite(&key(&r), &key(base))?;
                }
                continue;
            }
            if regex!(r"^%[\w.]+ = (?:fpext|fptrunc|sitofp|uitofp|fptosi|fptoui) ").is_match(l) {
                // only the half side has a kind; it joins through its other uses
                continue;
            }
            if regex!(r"^%[\w.]+ = (?:icmp|ptrtoint|inttoptr) ").is_match(l) {
                continue; // pointer arithmetic: no value of a kind
            }
            if regex!(r"^%[\w.]+ = (?:bitcast|addrspacecast) ").is_match(l) {
                // both sides half-ish: one kind; else a boundary
                let to = regex!(r" to ([^\n]+)$").captures(l).map(|c| c[1].to_string()).unwrap_or_default();
                if let (Some(r), Some(v)) = (&result, half_values.first()) {
                    if halfish(&to) {
                        sets.unite(&key(r), &key(v))?;
                    }
                }
                continue;
            }
            if let Some(c) = regex!(r#"^(?:(%[\w.]+) = )?(?:tail )?call (?:fast )?([^@]*?) @("?[\w.$]+"?)\(([^\n]*)\)"#).captures(l) {
                let callee = c[3].to_string();
                let args = split_args(&c[4]);
                let callee_name = callee.trim_matches('"').to_string();
                if let Some(m) = regex!(r"^__msl_(bf16_to_f16|f16_to_bf16)(?:_v\d)?$").captures(&callee_name) {
                    let (arg_k, res_k) = if &m[1] == "bf16_to_f16" { (Kind::Bf, Kind::Half) } else { (Kind::Half, Kind::Bf) };
                    for (_, v) in ps.iter().filter(|(_, v)| v.starts_with('%')) {
                        sets.mark(&key(v), arg_k)?;
                    }
                    if let Some(r) = &result {
                        sets.mark(&key(r), res_k)?;
                    }
                    continue;
                }
                if callee_name.starts_with("air.") || callee_name.starts_with("llvm.") {
                    // an intrinsic on halves is half's (Xcode takes bfloat through float): a marked boundary
                    let k = if callee_name.contains("f16") { Some(Kind::Half) } else { None };
                    if let Some(k) = k {
                        for (_, v) in ps.iter().filter(|(_, v)| v.starts_with('%')) {
                            sets.mark(&key(v), k)?;
                        }
                        if let Some(r) = &result {
                            if halfish(c[2].trim()) {
                                sets.mark(&key(r), k)?;
                            }
                        }
                    }
                    continue;
                }
                if !params.contains_key(&callee) {
                    if let Some((ret, kinds)) = sigs.get(&callee_name) {
                        for (i, a) in args.iter().enumerate() {
                            if let Some((t, v)) = pairs(a.trim()).first() {
                                if v.starts_with('%') && halfish(t) {
                                    if let Some(Some(k)) = kinds.get(i) {
                                        sets.mark(&key(v), *k)?;
                                    }
                                }
                            }
                        }
                        if let (Some(r), Some(k)) = (&result, ret) {
                            if halfish(c[2].trim()) {
                                sets.mark(&key(r), *k)?;
                            }
                        }
                    }
                }
                if let Some(cps) = params.get(&callee) {
                    for (i, a) in args.iter().enumerate() {
                        let a = a.trim();
                        if let Some((t, v)) = pairs(a).first() {
                            if v.starts_with('%') && halfish(t) {
                                if let Some((_, pn)) = cps.get(i) {
                                    sets.unite(&key(v), &format!("{callee}::{pn}"))?;
                                }
                            }
                        }
                    }
                    if let Some(r) = &result {
                        if halfish(c[2].trim()) {
                            sets.unite(&key(r), &format!("{callee}::ret"))?;
                        }
                    }
                }
                continue;
            }
            if let Some(c) = regex!(r"^ret ((?:<\d+ x half>|half)) (%[\w.]+)$").captures(l) {
                let _ = &c[1];
                sets.unite(&key(&c[2]), &format!("{fname}::ret"))?;
                continue;
            }
            // arithmetic, comparisons, phis, selects, vector ops, allocas: one kind over the line
            // (every value named on it; an index or a condition joined along does no harm, a
            // value of another type is never asked for a kind)
            if !regex!(r"^%[\w.]+ = (?:alloca|phi|select|f(?:add|sub|mul|div|rem|neg|cmp)|insertelement|extractelement|shufflevector|freeze) ").is_match(l) {
                if !half_values.is_empty() || regex!(r"\bhalf\b").is_match(l) {
                    return Err(format!("bfloat: an instruction on halves this doesn't read, in {fname}: {l}"));
                }
                continue;
            }
            let fcmp = regex!(r"^%[\w.]+ = fcmp").is_match(l);
            let body = if fcmp { l.splitn(2, " = ").nth(1).unwrap_or("") } else { l };
            let all: Vec<String> = regex!(r"%[\w.]+").find_iter(body).map(|m| m.as_str().to_string()).collect();
            for w in all.windows(2) {
                sets.unite(&key(&w[0]), &key(&w[1]))?;
            }
        }
    }
    // every half-typed value has a kind
    let mut unknown: Vec<String> = Vec::new();
    let mut bf: HashMap<String, bool> = HashMap::new(); // fn::%v -> is bfloat
    for &(s, e) in &fns {
        let f = &ir[s..e];
        let head = f.lines().next().unwrap_or("");
        let Some(c) = regex!(r#"^define [^\n]*@("?[\w.$]+"?)\("#).captures(head) else { continue };
        let fname = c[1].to_string();
        let mut seen: Vec<String> = Vec::new();
        for line in f.lines() {
            for (_, v) in pairs(line) {
                if v.starts_with('%') && !seen.contains(&v) {
                    seen.push(v);
                }
            }
            if let Some(r) = lhs(line) {
                let rt = regex!(r"= (?:tail )?(?:call (?:fast )?)?(?:load |alloca |phi |select i1 %[\w.]+, )?((?:<\d+ x half>|\[\d+ x half\]|half)(?: addrspace\(\d+\))?\**)").captures(line).map(|c| c[1].to_string());
                let to = regex!(r" to ((?:<\d+ x half>|half)(?: addrspace\(\d+\))?\**)$").captures(line).map(|c| c[1].to_string());
                if rt.is_some() || to.is_some() || regex!(r"= getelementptr (?:inbounds )?(?:<\d+ x half>|half|\[\d+ x half\])").is_match(line) {
                    if !seen.contains(&r.to_string()) {
                        seen.push(r.to_string());
                    }
                }
            }
        }
        for v in seen {
            let k = format!("{fname}::{v}");
            match sets.kind_of(&k) {
                Some(Kind::Bf) => {
                    bf.insert(k, true);
                }
                Some(Kind::Half) => {
                    bf.insert(k, false);
                }
                None => unknown.push(k),
            }
        }
    }
    if !unknown.is_empty() {
        let mut detail = Vec::new();
        let index: Vec<(String, usize)> = sets.index.clone().into_iter().collect();
        for u in unknown.iter().take(4) {
            let r = index.iter().find(|(k, _)| k == u).map(|(_, i)| *i).map(|i| sets.find(i));
            let mut members = Vec::new();
            for (k, i) in &index {
                if Some(sets.find(*i)) == r && members.len() < 8 {
                    members.push(k.clone());
                }
            }
            detail.push(format!("{u} [with {}]", members.join(", ")));
        }
        let mut shown = String::new();
        if let Some((fname, _)) = unknown[0].split_once("::") {
            for &(s0, e0) in &fns {
                if ir[s0..e0].lines().next().map_or(false, |h| h.contains(&format!("@{fname}("))) {
                    shown = ir[s0..e0].lines().filter(|l| l.contains("half")).take(10).map(|l| format!("\n    {}", l.trim())).collect();
                }
            }
        }
        return Err(format!("bfloat: the kind (half or bfloat) of {} half-typed value{} can't be proven: {}{shown}", unknown.len(), if unknown.len() == 1 { "" } else { "s" }, detail.join("; ")));
    }
    if !bf.values().any(|b| *b) {
        return Ok(ir.to_string());
    }
    // struct fields of bfloat kind
    let mut struct_fields: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (name, i) in sets.index.clone() {
        if let Some((sname, idx)) = name.rsplit_once('#') {
            if !sname.contains("::") {
                let r = sets.find(i);
                if sets.kind[r] == Some(Kind::Bf) {
                    struct_fields.entry(sname.to_string()).or_default().push(idx.parse().unwrap_or(usize::MAX));
                }
            }
        }
    }
    // lowering
    let mut out = String::with_capacity(ir.len() + 1024);
    let mut declares: Vec<String> = Vec::new();
    let mut pos = 0;
    for &(s, e) in &fns {
        out.push_str(&ir[pos..s]);
        let f = &ir[s..e];
        let head = f.lines().next().unwrap_or("");
        let fname = regex!(r#"^define [^\n]*@("?[\w.$]+"?)\("#).captures(head).map(|c| c[1].to_string()).unwrap_or_default();
        let (folded, new_bf) = fold_arithmetic(f, &|v: &str| bf.get(&format!("{fname}::{v}")).copied().unwrap_or(false));
        for v in new_bf {
            bf.insert(format!("{fname}::{v}"), true);
        }
        let f = folded.as_str();
        let is_bf = |v: &str| bf.get(&format!("{fname}::{v}")).copied().unwrap_or(false);
        let ret_bf = sets.kind_of(&format!("{fname}::ret")) == Some(Kind::Bf);
        for line in f.lines() {
            if line.starts_with("define ") {
                // the return type by the ret slot's kind, the parameters each by its own
                let nl = if ret_bf { regex!(r"^(define (?:\w+ )*?)((?:<\d+ x half>|half)) @").replace(line, |c: &regex::Captures| format!("{}{} @", &c[1], bf_type(&c[2]))).to_string() } else { line.to_string() };
                let ps2 = pairs(&nl);
                let mut nl2 = nl.clone();
                for (t, v) in &ps2 {
                    if v.starts_with('%') && is_bf(v) {
                        let re = Regex::new(&format!(r"{}((?: \w+(?:\(\d+\))?)*) {}\b", regex::escape(t), regex::escape(v))).unwrap();
                        nl2 = re.replace(&nl2, format!("{}$1 {v}", bf_type(t)).as_str()).to_string();
                    }
                }
                out.push_str(&nl2);
                out.push('\n');
                continue;
            }
            let l = line.trim();
            let ps = pairs(line);
            let result = lhs(line);
            let result_bf = result.map(is_bf).unwrap_or(false);
            if let Some(c) = regex!(r"^(\s*)(%[\w.]+) = (?:tail )?call (?:fast )?(?:noundef )?((?:<\d+ x half>|half)) @__msl_(bf16_to_f16|f16_to_bf16)(?:_v\d)?\(((?:<\d+ x half>|half)) (?:noundef )?(%[\w.]+)\)").captures(line) {
                let (ind, r, rt, dir, at, v) = (&c[1], &c[2], &c[3], &c[4], &c[5], &c[6]);
                let to_bf = dir == "f16_to_bf16";
                let (to_t, from_t) = (if to_bf { bf_type(rt) } else { rt.to_string() }, if to_bf { at.to_string() } else { bf_type(at) });
                let (Some(ds), Some(ss)) = (conv_suffix(&to_t, to_bf), conv_suffix(&from_t, !to_bf)) else { return Err(format!("bfloat: no conversion for {l}")) };
                let name = format!("air.convert.f.{ds}.f.{ss}");
                out.push_str(&format!("{ind}{r} = tail call fast {to_t} @{name}({from_t} {v})\n"));
                let d = format!("declare {to_t} @{name}({from_t})");
                if !declares.contains(&d) {
                    declares.push(d);
                }
                continue;
            }
            let any_bf = ps.iter().any(|(_, v)| v.starts_with('%') && is_bf(v)) || result_bf;
            if !any_bf {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            // a call: each operand by its own kind, the return type by the result's
            if regex!(r"^(?:%[\w.]+ = )?(?:tail )?call ").is_match(l) {
                let mut nl = line.to_string();
                for (t, v) in &ps {
                    if v.starts_with('%') && is_bf(v) {
                        let re = Regex::new(&format!(r"{}((?: \w+(?:\(\d+\))?)*) {}\b", regex::escape(t), regex::escape(v))).unwrap();
                        nl = re.replace(&nl, format!("{}$1 {v}", bf_type(t)).as_str()).to_string();
                    }
                }
                if result_bf {
                    nl = regex!(r"= ((?:tail )?call (?:fast )?(?:noundef )?)((?:<\d+ x half>|half)) @").replace(&nl, |c: &regex::Captures| format!("= {}{} @", &c[1], bf_type(&c[2]))).to_string();
                }
                out.push_str(&nl);
                out.push('\n');
                continue;
            }
            // a line whose half values are all bfloat: types and constants over the whole line
            // (the result counts too: a call taking a bfloat may return a half)
            let result_half = result.map_or(false, |r| bf.get(&format!("{fname}::{r}")) == Some(&false));
            let mixed = result_half || ps.iter().any(|(_, v)| v.starts_with('%') && !is_bf(v));
            if !mixed {
                let mut nl = line.to_string();
                nl = regex!(r"\bhalf\b").replace_all(&nl, "bfloat").to_string();
                nl = reencode(&nl);
                out.push_str(&nl);
                out.push('\n');
                continue;
            }
            // a define's parameters or a call's arguments of both kinds: each operand by its own kind
            if l.starts_with("define ") || regex!(r"^(?:%[\w.]+ = )?(?:tail )?call ").is_match(l) {
                let mut nl = line.to_string();
                for (t, v) in &ps {
                    if v.starts_with('%') && is_bf(v) {
                        let from = format!("{t} {v}");
                        let to = format!("{} {v}", bf_type(t));
                        nl = nl.replacen(&from, &to, 1);
                        // (with attributes between type and name)
                        let re = Regex::new(&format!(r"{}((?: \w+(?:\(\d+\))?)*) {}\b", regex::escape(t), regex::escape(v))).unwrap();
                        nl = re.replace(&nl, format!("{}$1 {v}", bf_type(t)).as_str()).to_string();
                    }
                }
                if result_bf {
                    nl = regex!(r"= ((?:tail )?call (?:fast )?(?:noundef )?)((?:<\d+ x half>|half)) @").replace(&nl, |c: &regex::Captures| format!("= {}{} @", &c[1], bf_type(&c[2]))).to_string();
                }
                out.push_str(&nl);
                out.push('\n');
                continue;
            }
            // mixed kinds on one line: a half and a bfloat met without a conversion
            return Err(format!("bfloat: half and bfloat values meet in {fname}: {l}"));
        }
        pos = e;
    }
    out.push_str(&ir[pos..]);
    // struct types, TBAA names, the declarations
    for (sname, idxs) in &struct_fields {
        let def = Regex::new(&format!(r#"(?m)^(%"?{}"? = type \{{ )(.*)( \}})$"#, regex::escape(sname))).unwrap();
        if let Some(c) = def.captures(&out) {
            let mut fields = split_args(&c[2]);
            for &i in idxs {
                if let Some(fl) = fields.get_mut(i) {
                    *fl = bf_type(fl);
                }
            }
            let line = format!("{}{}{}", &c[1], fields.join(", "), &c[3]);
            out = def.replace(&out, line.as_str()).to_string();
        }
    }
    out = regex!(r"(?m)^declare [^\n]*@__msl_(?:bf16_to_f16|f16_to_bf16)(?:_v\d)?\([^\n]*\n\n?").replace_all(&out, "").to_string();
    out = out.replace("!\"__fp16\"", "!\"bfloat\"");
    if !declares.is_empty() {
        let at = out.rfind("\n}\n").map(|i| i + 3).unwrap_or(out.len());
        let block: String = declares.iter().map(|d| format!("\n{d}\n")).collect();
        out.insert_str(at, &block);
    }
    Ok(out)
}


/// clang computes with `__fp16` as with a storage type: an operation on bfloats is done in float
/// (`fpext`, the float operation, `fptrunc`), a conversion from an integer goes through float, one
/// to an integer from float. Xcode's front end computes in bfloat itself (probes5: `fadd fast
/// bfloat`, `fadd fast <2 x bfloat>`, `air.convert.f.bf16.s.i32`). For values already proven
/// bfloat, those float round trips are folded back into bfloat operations: an `fptrunc` to a
/// bfloat of a tree of float operations whose leaves are `fpext`s of bfloats (each intermediate used
/// once) becomes that tree in bfloat; an `fptrunc` to a bfloat of an integer's `sitofp`/`uitofp`
/// to float converts the integer directly; an `fptosi`/`fptoui` of a bfloat's `fpext` converts the
/// bfloat directly. Returns the function and the names of the values it adds (bfloats).
fn fold_arithmetic(f: &str, is_bf: &dyn Fn(&str) -> bool) -> (String, Vec<String>) {
    let mut lines: Vec<Option<String>> = f.lines().map(|l| Some(l.to_string())).collect();
    let mut def: HashMap<String, usize> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        if let Some(r) = lhs(l.as_deref().unwrap_or("")) {
            def.insert(r.to_string(), i);
        }
    }
    let uses = |lines: &Vec<Option<String>>, v: &str| -> usize {
        let re = Regex::new(&format!(r"{}\b", regex::escape(v))).unwrap();
        lines.iter().flatten().map(|l| {
            let body = match lhs(l) {
                Some(r) if r == v => &l[l.find(" = ").unwrap() + 3..],
                _ => l.as_str(),
            };
            re.find_iter(body).filter(|m| body[m.end()..].chars().next().map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '.'))).count()
        }).sum()
    };
    let float_ty = r"(?:<\d+ x float>|float)";
    let half_ty = r"(?:<\d+ x half>|half)";
    let fpext = Regex::new(&format!(r"^\s*(%[\w.]+) = fpext ({half_ty}) (%[\w.]+) to {float_ty}$")).unwrap();
    let fop = Regex::new(&format!(r"^\s*(%[\w.]+) = (fadd|fsub|fmul|fdiv|frem)((?: (?:fast|nnan|ninf|nsz|arcp|contract|afn|reassoc))*) {float_ty} (%[\w.]+), (%[\w.]+)$")).unwrap();
    let fneg = Regex::new(&format!(r"^\s*(%[\w.]+) = fneg((?: (?:fast|nnan|ninf|nsz|arcp|contract|afn|reassoc))*) {float_ty} (%[\w.]+)$")).unwrap();
    let mut added: Vec<String> = Vec::new();
    let mut n = 0;
    // a value as a bfloat expression: (name of the bfloat value, the new lines, the lines removed)
    fn build(v: &str, lines: &Vec<Option<String>>, def: &HashMap<String, usize>, is_bf: &dyn Fn(&str) -> bool, uses: &dyn Fn(&Vec<Option<String>>, &str) -> usize, re: (&Regex, &Regex, &Regex), ty: &str, n: &mut usize, out: &mut Vec<String>, removed: &mut Vec<usize>, added: &mut Vec<String>) -> Option<String> {
        let i = *def.get(v)?;
        let l = lines[i].as_deref()?;
        if uses(lines, v) != 1 {
            return None;
        }
        if let Some(c) = re.0.captures(l) {
            if &c[2] == ty && is_bf(&c[3]) {
                removed.push(i);
                return Some(c[3].to_string());
            }
            return None;
        }
        if let Some(c) = re.1.captures(l) {
            let a = build(&c[4], lines, def, is_bf, uses, re, ty, n, out, removed, added)?;
            let b = build(&c[5], lines, def, is_bf, uses, re, ty, n, out, removed, added)?;
            *n += 1;
            let name = format!("{}.bf{}", &c[1], n);
            out.push(format!("  {name} = {}{} {ty} {a}, {b}", &c[2], &c[3]));
            removed.push(i);
            added.push(name.clone());
            return Some(name);
        }
        if let Some(c) = re.2.captures(l) {
            let a = build(&c[3], lines, def, is_bf, uses, re, ty, n, out, removed, added)?;
            *n += 1;
            let name = format!("{}.bf{}", &c[1], n);
            out.push(format!("  {name} = fneg{} {ty} {a}", &c[2]));
            removed.push(i);
            added.push(name.clone());
            return Some(name);
        }
        None
    }
    let trunc = Regex::new(&format!(r"^(\s*)(%[\w.]+) = fptrunc ({float_ty}) (%[\w.]+) to ({half_ty})$")).unwrap();
    let toint = Regex::new(r"^(\s*)(%[\w.]+) = (fptosi|fptoui) ((?:<\d+ x float>|float)) (%[\w.]+) to (\S+)$").unwrap();
    let fromint = Regex::new(r"^\s*(%[\w.]+) = (sitofp|uitofp) (\S+(?: x \S+>)?) (%[\w.]+) to (?:<\d+ x float>|float)$").unwrap();
    for i in 0..lines.len() {
        let Some(l) = lines[i].clone() else { continue };
        if let Some(c) = trunc.captures(&l) {
            if !is_bf(&c[2]) {
                continue;
            }
            let (ind, t, src, ty) = (c[1].to_string(), c[2].to_string(), c[4].to_string(), c[5].to_string());
            // an integer's conversion through float
            if let Some(&j) = def.get(&src) {
                if let Some(d) = lines[j].as_deref().and_then(|x| fromint.captures(x)) {
                    if uses(&lines, &src) == 1 {
                        lines[i] = Some(format!("{ind}{t} = {} {} {} to {ty}", &d[2], &d[3], &d[4]));
                        lines[j] = None;
                        continue;
                    }
                }
            }
            // a tree of float operations on bfloats
            let (mut out, mut removed) = (Vec::new(), Vec::new());
            let mut new_added = Vec::new();
            if let Some(Some(j)) = def.get(&src).map(|j| Some(*j)) {
                let is_op = lines[j].as_deref().map_or(false, |x| fop.is_match(x) || fneg.is_match(x));
                if is_op {
                    if let Some(v) = build(&src, &lines, &def, is_bf, &uses, (&fpext, &fop, &fneg), &ty, &mut n, &mut out, &mut removed, &mut new_added) {
                        // the last line built computes the result: named as the fptrunc was
                        let last = out.pop().unwrap();
                        let renamed = last.replacen(&v, &t, 1);
                        let mut block = out.join("\n");
                        if !block.is_empty() {
                            block.push('\n');
                        }
                        block.push_str(&format!("{ind}{}", renamed.trim_start()));
                        lines[i] = Some(block);
                        for r in removed {
                            lines[r] = None;
                        }
                        new_added.retain(|x| x != &v);
                        added.extend(new_added);
                        continue;
                    }
                }
            }
        }
        if let Some(c) = toint.captures(&l) {
            let (ind, r, op, src, to) = (c[1].to_string(), c[2].to_string(), c[3].to_string(), c[5].to_string(), c[6].to_string());
            if let Some(&j) = def.get(&src) {
                if let Some(d) = lines[j].as_deref().and_then(|x| fpext.captures(x)) {
                    if is_bf(&d[3]) && uses(&lines, &src) == 1 {
                        lines[i] = Some(format!("{ind}{r} = {op} {} {} to {to}", &d[2], &d[3]));
                        lines[j] = None;
                    }
                }
            }
        }
    }
    let mut text: String = lines.into_iter().flatten().collect::<Vec<_>>().join("\n");
    if f.ends_with('\n') {
        text.push('\n');
    }
    (text, added)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A demangler for the tests: the handful of names they use, as llvm-cxxfilt prints them.
    fn demangle(names: &[String]) -> Result<Vec<String>, String> {
        Ok(names
            .iter()
            .map(|n| match n.as_str() {
                "_Z5twiceIDhET_S0_" => "half twice<half>(half)".to_string(),
                "_Z5twiceIDF16_ET_S0_" => "_Float16 twice<_Float16>(_Float16)".to_string(),
                "_Z4passDh" => "pass(half)".to_string(),
                other => other.to_string(),
            })
            .collect())
    }

    const TBAA: &str = "!0 = !{!\"Simple C++ TBAA\"}\n!1 = !{!\"omnipotent char\", !0, i64 0}\n!2 = !{!\"__fp16\", !1, i64 0}\n!3 = !{!\"_Float16\", !1, i64 0}\n!4 = !{!2, !2, i64 0}\n!5 = !{!3, !3, i64 0}\n";

    #[test]
    fn mixed_half_and_bfloat_kernel_keeps_each_kind() {
        // o = float(a) + float(h), with a bfloat and h half: each load keeps its own type
        let ir = format!(
            "define void @k(half addrspace(1)* %a, half addrspace(1)* %h, float addrspace(1)* %o) {{\n\
             entry:\n\
             \x20 %x = load half, half addrspace(1)* %a, align 2, !tbaa !4\n\
             \x20 %y = load half, half addrspace(1)* %h, align 2, !tbaa !5\n\
             \x20 %ex = fpext half %x to float\n\
             \x20 %ey = fpext half %y to float\n\
             \x20 %s = fadd fast float %ex, %ey\n\
             \x20 store float %s, float addrspace(1)* %o, align 4\n\
             \x20 ret void\n\
             }}\n{TBAA}"
        );
        let out = lower(&format!("; module\n{ir}"), &demangle).unwrap();
        assert!(out.contains("%x = load bfloat, bfloat addrspace(1)* %a"), "{out}");
        assert!(out.contains("%y = load half, half addrspace(1)* %h"), "{out}");
        assert!(out.contains("%ex = fpext bfloat %x to float"), "{out}");
        assert!(out.contains("%ey = fpext half %y to float"), "{out}");
        assert!(out.contains("define void @k(bfloat addrspace(1)* %a, half addrspace(1)* %h"), "{out}");
        assert!(out.contains("!{!\"bfloat\", !1, i64 0}"), "{out}");
    }

    #[test]
    fn a_value_of_unproven_kind_fails() {
        // a half computed from a float and returned by a function no signature names: no kind
        let ir = format!("define half @f(float %v) {{\nentry:\n  %t = fptrunc float %v to half\n  ret half %t\n}}\n\ndefine void @k(half addrspace(1)* %a) {{\nentry:\n  %x = load half, half addrspace(1)* %a, align 2, !tbaa !4\n  ret void\n}}\n{TBAA}");
        let e = lower(&format!("; module\n{ir}"), &demangle).unwrap_err();
        assert!(e.contains("can't be proven") && e.contains("f::%t"), "{e}");
    }

    #[test]
    fn half_and_bfloat_meeting_fails() {
        // a bfloat load stored through a half's pointer: contradicting marks
        let ir = format!("define void @k(half addrspace(1)* %a, half addrspace(1)* %h) {{\nentry:\n  %x = load half, half addrspace(1)* %a, align 2, !tbaa !4\n  store half %x, half addrspace(1)* %h, align 2, !tbaa !5\n  ret void\n}}\n{TBAA}");
        assert!(lower(&format!("; module\n{ir}"), &demangle).is_err());
    }

    #[test]
    fn signatures_name_the_kinds_of_parameters_and_template_returns() {
        // twice<bfloat> computes in float (clang's __fp16): its truncated result is a bfloat by its signature
        let ir = format!(
            "define half @_Z5twiceIDhET_S0_(half %x) {{\nentry:\n  %e = fpext half %x to float\n  %s = fadd fast float %e, %e\n  %t = fptrunc float %s to half\n  ret half %t\n}}\n\n\
             define void @k(half addrspace(1)* %a) {{\nentry:\n  %x = load half, half addrspace(1)* %a, align 2, !tbaa !4\n  %c = call half @_Z5twiceIDhET_S0_(half %x)\n  store half %c, half addrspace(1)* %a, align 2, !tbaa !4\n  ret void\n}}\n{TBAA}"
        );
        let out = lower(&format!("; module\n{ir}"), &demangle).unwrap();
        assert!(out.contains("define bfloat @_Z5twiceIDhET_S0_(bfloat %x)"), "{out}");
        assert!(out.contains("%c = call bfloat @_Z5twiceIDhET_S0_(bfloat %x)"), "{out}");
    }

    #[test]
    fn float_round_trips_fold_into_bfloat_arithmetic() {
        let ir = format!(
            "define void @k(half addrspace(1)* %a, half addrspace(1)* %b) {{\nentry:\n  %x = load half, half addrspace(1)* %a, align 2, !tbaa !4\n  %y = load half, half addrspace(1)* %b, align 2, !tbaa !4\n  %ex = fpext half %x to float\n  %ey = fpext half %y to float\n  %s = fadd fast float %ex, %ey\n  %t = fptrunc float %s to half\n  store half %t, half addrspace(1)* %b, align 2, !tbaa !4\n  ret void\n}}\n{TBAA}"
        );
        let out = lower(&format!("; module\n{ir}"), &demangle).unwrap();
        assert!(out.contains("%t = fadd fast bfloat %x, %y"), "{out}");
        assert!(!out.contains("fpext"), "{out}");
    }

    #[test]
    fn demangled_types() {
        assert_eq!(type_kind("half vector[4] const AS1*"), Some(Kind::Bf));
        assert_eq!(type_kind("_Float16&"), Some(Kind::Half));
        assert_eq!(type_kind("mlx::complex_t<half>"), None);
        assert_eq!(signature_kinds("half twice<half>(half)"), Some((Some(Kind::Bf), vec![Some(Kind::Bf)])));
        assert_eq!(signature_kinds("metal::__half(half)"), Some((None, vec![Some(Kind::Bf)])));
        assert_eq!(signature_kinds("k_vec4(half vector[4] const AS1*, float vector[4] AS1*, unsigned int)"), Some((None, vec![Some(Kind::Bf), None, None])));
        assert_eq!(half_to_bf16(0x3E00), 0x3FC0); // 1.5
    }
}
