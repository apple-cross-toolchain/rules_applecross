//! The source rewrite: what clang 15 compiling C++ can't take from MSL as is.
//! Runs on preprocessed text (the stdlib included), once for the AST pass and
//! once for codegen.

use crate::text::{at, balanced, before, cast_keyword_before, is_word, replace_all, replace_where, split_source_args as split_args};
use regex::{Captures, Regex};
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub const AS1: &str = "__attribute__((address_space(1)))";
pub const AS2: &str = "__attribute__((address_space(2)))";
pub const AS3: &str = "__attribute__((address_space(3)))";

/// A `template [[host_name("n")]] kernel F_t f<args>;` instantiation.
#[derive(Clone, Debug)]
pub struct Instance {
    pub host_name: String,
    pub template: String,
    pub args: String,
}

#[derive(Clone, Debug)]
pub struct FunctionConstant {
    pub index: u32,
    pub name: String,
}

/// What the rewrite learns about the source.
#[derive(Default, Debug)]
pub struct Rewritten {
    pub code: String,
    pub instances: Vec<Instance>,
    /// In source order.
    pub constants: Vec<FunctionConstant>,
    /// Constants tested with is_function_constant_defined.
    pub checked: BTreeSet<String>,
    /// Constexpr sampler states, in source order.
    pub samplers: Vec<u64>,
    /// The constants arguments are bound on (`[[buffer(n), function_constant(c)]]`), in order of first use.
    pub predicates: Vec<String>,
}

macro_rules! regex {
    ($r:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());
        &*RE
    }};
}

/// `ast_mode`: the AST pass's source (address spaces as attributes, attributes as
/// annotations); `mangle`: the one of those for Xcode's mangled names.
pub fn rewrite(src: &str, ast_mode: bool, mangle: bool, air: (u32, u32)) -> Result<Rewritten, String> {
    let mut r = Rewritten::default();
    // Metal 3.2's `coherent(system)` / `coherent(device)` on a buffer: an annotation the AST pass reads
    // (ir::coherent_accesses then makes its loads and stores AIR's coherent ones)
    // (`device` is a macro, expanded by now: to an address space, or to nothing)
    let src = &replace_all(src, regex!(r"\bcoherent\s*\(\s*(system|device|__attribute__\(\(address_space\(1\)\)\)|)\s*\)"), |c| {
        format!("__MSL_ATTR(\"msl:coherent({})\")", if &c[1] == "system" { "system" } else { "device" })
    });
    let mut s = attributes(src);
    // the AST pass reads instances' signatures alone: their bodies, in address spaces our
    // stdlib's flat functions don't take, would make the specializations invalid
    s = host_names(&s, &mut r.instances, !(ast_mode && !mangle));
    s = member_address_spaces(&s);
    s = array_parameters(&s);
    s = threadgroup_locals(&s, ast_mode);
    if !ast_mode {
        s = flat_duplicates(&s);
    }
    // the attribute form of a stage qualifier (`[[kernel]] void f(...)`, MLX)
    s = replace_all(&s, regex!(r"\[\[\s*__msl_stage_(kernel|vertex|fragment)\s*\]\]"), |c| format!("__msl_stage_{}", &c[1]));
    s = replace_all(&s, regex!(r"\b__msl_stage_(kernel|vertex|fragment)\b"), |c| {
        format!("static __MSL_ATTR(\"msl.stage:{}\") __attribute__((always_inline, used))", &c[1])
    });
    s = function_constants(&s, &mut r)?;
    s = program_scope_constants(&s);
    s = direct_init(&s);
    // (not a declarator's parentheses: `thread float2 (*b)[2]`)
    s = replace_where(
        &s,
        regex!(r"\b((?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|bfloat|float)[234])\s*\("),
        |s, c| !regex!(r"^\s*[*&]+\s*[A-Za-z_]\w*\s*\)").is_match(&s[c.get(0).unwrap().end()..]),
        |c| format!("metal::__vec<{}>(", &c[1]),
    );
    s = replace_vec_ctors(&s);
    // the scalar casts half(x) and bfloat(x): a conversion between the two is an intrinsic
    // (not a declarator's parentheses, not a member or qualified name)
    s = replace_where(
        &s,
        regex!(r"\b(half|bfloat)\s*\("),
        |s, c| {
            let m = c.get(0).unwrap();
            let before = s[..m.start()].chars().last().unwrap_or(' ');
            !(before == ':' || before == '.' || before == '>' || before == '_' || before.is_alphanumeric()) && !regex!(r"^\s*[*&]+\s*[A-Za-z_]\w*\s*\)").is_match(&s[m.end()..])
        },
        |c| format!("metal::__{}(", &c[1]),
    );
    s = vector_casts(&s);
    s = typed_casts(&s);
    s = lazy_vector_args(&s);
    s = replace_where(
        &s,
        regex!(r"\b((?:float|half)[234]x[234])\s*\("),
        |s, c| {
            let b = before(s, c.get(0).unwrap().start());
            !is_word(b) && b != b':'
        },
        |c| format!("metal::__mat<metal::{}>(", &c[1]),
    );
    // The AST pass sees attributes as annotations; codegen doesn't see them.
    s = replace_all(&s, regex!(r#"__MSL_ATTR\(("(?:[^"\\]|\\.)*")\)"#), |c| {
        if ast_mode {
            format!("__attribute__((annotate({})))", &c[1])
        } else {
            String::new()
        }
    });
    // (and one with an argument clang evaluates: up to the closing parenthesis, nested ones included)
    s = replace_all(&s, regex!(r#"__MSL_ATTR_VALUE\(("(?:[^"\\]|\\.)*"),\s*((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)"#), |c| {
        if ast_mode {
            format!("__attribute__((annotate({}, {})))", &c[1], &c[2])
        } else {
            String::new()
        }
    });
    // MSL has no double: unsuffixed floating literals are float.
    s = replace_where(
        &s,
        regex!(r"(\d+\.\d*(?:[eE][-+]?\d+)?|\.\d+(?:[eE][-+]?\d+)?|\d+[eE][-+]?\d+)"),
        |s, c| {
            let m = c.get(0).unwrap();
            let (b, a) = (before(s, m.start()), at(s, m.end()));
            !is_word(b) && b != b'.' && !is_word(a) && a != b'.'
        },
        |c| format!("{}f", &c[1]),
    );
    // Half literals: 0.5h
    s = replace_where(
        &s,
        regex!(r"(\d+\.\d*|\.\d+|\d+)((?:[eE][-+]?\d+)?)[hH]\b"),
        |s, c| {
            let b = before(s, c.get(0).unwrap().start());
            !is_word(b) && b != b'.'
        },
        |c| format!("((half){}{})", &c[1], &c[2]),
    );
    r.code = samplers(&s, air, &mut r.samplers)?;
    Ok(r)
}

/// `[[a, b(c)]]` -> `__MSL_ATTR("msl:a") __MSL_ATTR("msl:b(c)")`.
fn attributes(src: &str) -> String {
    replace_all(src, regex!(r"\[\[\s*((?:[^\[\]]|\[[^\[\]]*\])*?)\s*\]\]"), |c| {
        // the preprocessor expanded address-space words inside attributes
        // (and codegen's marker: `[[threadgroup(0)]]`)
        let body = c[1].replace("__msl_threadgroup", "threadgroup");
        let mut body = replace_all(&body, regex!(r"__attribute__\(\(address_space\((\d)\)\)\)"), |a| {
            match &a[1] {
                "1" => "device",
                "2" => "constant",
                _ => "threadgroup",
            }
            .to_string()
        });
        if body.trim_start().starts_with('(') {
            // [[threadgroup(0)]] with `threadgroup` expanded to nothing
            body = format!("threadgroup{}", body.trim_start());
        }
        // the attribute form of a stage qualifier (`[[kernel]] void f(...)`, MLX)
        if let Some(st) = regex!(r"^__msl_stage_(kernel|vertex|fragment)$").captures(body.trim()) {
            return format!(" __msl_stage_{} ", &st[1]);
        }
        let mut parts = Vec::new();
        let (mut depth, mut cur) = (0i32, String::new());
        for ch in body.chars() {
            if ch == ',' && depth == 0 {
                parts.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            match ch {
                '(' | '<' => depth += 1,
                ')' | '>' => depth -= 1,
                _ => {}
            }
            cur.push(ch);
        }
        parts.push(cur.trim().to_string());
        // a stage among other attributes (`[[kernel, max_total_threads_per_threadgroup(n)]]`, MLX)
        // stays a stage qualifier, not an annotation
        let attrs = parts
            .iter()
            .filter(|p| !p.is_empty())
            .map(|p| match regex!(r"^__msl_stage_(kernel|vertex|fragment)$").captures(p) {
                Some(st) => format!("__msl_stage_{}", &st[1]),
                // an integer argument clang evaluates (a template parameter, `BLOCK_THREADS`, in MLX's sort)
                None => match regex!(r"^(max_total_threads_per_threadgroup)\s*\((.*)\)$").captures(p) {
                    Some(m) => format!("__MSL_ATTR_VALUE(\"msl:{}\", {})", &m[1], &m[2]),
                    None => format!("__MSL_ATTR(\"msl:{}\")", joined_literals(p).replace('"', "\\\"")),
                },
            })
            .collect::<Vec<_>>()
            .join(" ");
        // set apart from the name it follows (`uint3 tgpig[[threadgroup_position_in_grid]]`)
        format!(" {attrs}")
    })
}

/// Adjacent string literals as one (`host_name("k_" "q4_0")`, built by a macro,
/// reaches us preprocessed): the compiler's own concatenation, which an attribute
/// read as text doesn't get.
fn joined_literals(p: &str) -> String {
    let b = p.as_bytes();
    let (mut out, mut i, mut open) = (String::new(), 0, false);
    while i < b.len() {
        let c = b[i];
        if open && c == b'\\' {
            // the escaped character, whatever its width
            out.push('\\');
            i += 1;
            if let Some(ch) = p[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            }
            continue;
        }
        if c == b'"' && open {
            let next = i + 1 + p[i + 1..].len() - p[i + 1..].trim_start().len();
            if b.get(next) == Some(&b'"') {
                i = next + 1;
                continue;
            }
        }
        if c == b'"' {
            open = !open;
        }
        let ch = p[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `template [[host_name("n")]] kernel F_t f<args>;` -> an explicit instantiation;
/// the entry point named n calls f<args> (llama.cpp and MLX declare kernels this way).
fn host_names(src: &str, out: &mut Vec<Instance>, bodies: bool) -> String {
    let pat = regex!(r#"\btemplate\s+__MSL_ATTR\("msl:host_name\(\s*\\"([^"\\]+)\\"\s*\)"\)\s*__msl_stage_(?:kernel|vertex|fragment)\s+([\w:]+|decltype\s*\((?:[^()]|\([^()]*\))*\))\s+([\w:]+)\s*([<(])"#);
    let b = src.as_bytes();
    let (mut res, mut pos) = (String::new(), 0);
    for c in pat.captures_iter(src) {
        let m = c.get(0).unwrap();
        if m.start() < pos {
            continue;
        }
        // (`void f(params);`, its template arguments deduced: MLX's conv.metal)
        let deduced = &c[4] == "(";
        let (mut j, mut d) = (m.end(), if deduced { 0 } else { 1i32 });
        if deduced {
            j = m.end() - 1;
        }
        while j < b.len() && d > 0 {
            match b[j] {
                b'<' | b'(' => d += 1,
                b'>' | b')' => d -= 1,
                _ => {}
            }
            j += 1;
        }
        let rest = &src[j..];
        let semi = rest.len() - rest.trim_start().len();
        // `F_t f<args>;`, or with the signature written out: `void f<args>(params);`
        let mut params = String::new();
        let mut semi = semi;
        if rest[semi..].starts_with('(') {
            let open = j + semi;
            let close = balanced(b, open, b'(', b')');
            let after = &src[close..];
            let s2 = after.len() - after.trim_start().len();
            if !after[s2..].starts_with(';') {
                continue;
            }
            params = src[open..close].to_string();
            semi = close - j + s2;
        } else if !rest[semi..].starts_with(';') {
            continue;
        }
        let args = if deduced { String::new() } else { src[m.end()..j - 1].to_string() };
        out.push(Instance { host_name: c[1].to_string(), template: c[3].to_string(), args: args.clone() });
        res.push_str(&src[pos..m.start()]);
        // the static_assert names the specialization for ast::program, which
        // clang resolves (typedefs, enumerators, expressions); it makes no code
        // without bodies, no instantiation: the static_assert's operand isn't evaluated
        let (ty, f) = (&c[2], &c[3]);
        if bodies {
            res.push_str(&format!("template {ty} {f}<{args}>{params}; "));
        }
        // the address as the declared function type, where one is (`F_t f<args>;`), to pick among overloads
        let address = if params.is_empty() {
            format!("static_cast<{ty} *>(&{f}<{args}>)")
        } else if deduced {
            format!("static_cast<{ty} (*){params}>(&{f})")
        } else {
            format!("&{f}<{args}>")
        };
        res.push_str(&format!("static_assert(sizeof({address}) > 0, \"msl.instance:{}\");", &c[1]));
        pos = j + semi + 1;
    }
    res.push_str(&src[pos..]);
    res
}

/// Codegen's `constant` (`__msl_constant`): `static` at program scope, where MSL's
/// variables are constants (and so internal, as Xcode's are), else `const`.
fn program_scope_constants(src: &str) -> String {
    const MARK: &str = "__msl_constant";
    if !src.contains(MARK) {
        return src.to_string();
    }
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    // braces that open a scope (true) or only group declarations (namespace, extern "C")
    let mut braces: Vec<bool> = Vec::new();
    let (mut parens, mut i, mut last) = (0i32, 0, 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'{' => {
                let head = src[src[..i].rfind(|c: char| c == ';' || c == '}' || c == '{').map_or(0, |x| x + 1)..i].trim();
                braces.push(!regex!(r#"^(?:inline\s+)?namespace\b|^extern\s*"C""#).is_match(head));
            }
            b'}' => {
                braces.pop();
            }
            _ if src[i..].starts_with(MARK) && (i == 0 || !is_word(b[i - 1])) && !is_word(at(src, i + MARK.len())) => {
                out.push_str(&src[last..i]);
                let program_scope = parens == 0 && !braces.iter().any(|s| *s);
                // static rather than const: internal as Xcode's, without clang's invariant.start after a dynamic initialiser
                let already = regex!(r"\bstatic\s*$").is_match(&out);
                // (nor on a static member's definition outside its class: `constant constexpr const
                // float T<6, 3, 8>::wt[8][8];` in MLX's conv.metal, whose storage the member has)
                let stmt = &src[i + MARK.len()..src[i..].find(';').map_or(src.len(), |e| i + e)];
                let declarator = stmt.split(['=', '{']).next().unwrap_or("").trim_end();
                let member = regex!(r"[A-Za-z_]\w*(?:\s*<[^;]*?>)?\s*::\s*[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)*$").is_match(declarator);
                // elsewhere read-only (MSL's constant memory is): a pointer to it takes a constant array
                out.push_str(if program_scope { if already || member { "" } else { "static" } } else { "const" });
                i += MARK.len();
                last = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push_str(&src[last..]);
    out
}

/// A kernel's threadgroup variables (`threadgroup float shmem[N];`), one per threadgroup:
/// statics, as Xcode has them (`@_ZZ<kernel>E5shmem = internal addrspace(3) global`).
/// Codegen has no address spaces, so its are marked by a section the IR pass
/// (ir::threadgroup_statics) moves to address space 3; elsewhere (pointers,
/// parameters) the word goes. The AST pass has the address space, which an
/// automatic variable may not have.
fn threadgroup_locals(src: &str, ast_mode: bool) -> String {
    const MARK: &str = "__msl_threadgroup";
    // (a line marker may come between: after a long comment, `# 323 "fft.h"`, MLX's rader_fft)
    let decl = regex!(r"([;{}]\s*(?:#[^\n]*\n\s*)*)(?:__msl_threadgroup|__attribute__\(\(address_space\(3\)\)\))(\s+[A-Za-z_][\w:]*(?:\s*<[^;{}()]*>)?\s+[A-Za-z_]\w*\s*[\[;])");
    if ast_mode {
        return decl.replace_all(src, "${1}static __attribute__((address_space(3)))${2}").to_string();
    }
    if !src.contains(MARK) {
        return src.to_string();
    }
    let s = decl.replace_all(src, "${1}static __attribute__((section(\"msl.threadgroup\")))${2}");
    replace_where(&s, regex!(r"__msl_threadgroup\s*"), |s, c| !is_word(before(s, c.get(0).unwrap().start())), |_| String::new())
}

/// `constant T x [[function_constant(i)]];` becomes an internal global copied at
/// static-init time from an external initializer the IR pass turns into AIR's.
/// The index may be an expression, its macros expanded (`[[function_constant(FC_FLASH_ATTN_EXT + 22)]]`
/// arrives as `300 + 22`).
fn function_constants(src: &str, r: &mut Rewritten) -> Result<String, String> {
    // (storage words may come first: MLX's STEEL_CONST is `static constant constexpr const`)
    let fc = regex!(r#"(?m)^[ \t]*(?:(?:static|constexpr|const)\s+)*(?:(?:__attribute__\(\(address_space\(2\)\)\)|__msl_constant)\s*)?([A-Za-z_][\w:<>, ]*?)\s+(\w+)\s*__MSL_ATTR\("msl:function_constant\(((?:[^"\\]|\\.)*)\)"\)\s*;"#);
    let index = |e: &str| integer_expr(e).and_then(|i| u32::try_from(i).ok()).ok_or_else(|| format!("function_constant({e}): an index we can't evaluate"));
    for c in fc.captures_iter(src) {
        r.constants.push(FunctionConstant { index: index(&c[3])?, name: c[2].to_string() });
    }
    // (its type without storage words and const, as the plain `constant T x` gives it: MLX's STEEL_CONST
    // is `static constant constexpr const`, and a const static's dynamic init is an invariant.start
    // on the constant address space, which LLVM 15's typed pointers reject)
    let ty = |t: &str| regex!(r"\b(?:static|constexpr|constant|__msl_constant|const)\b\s*").replace_all(t, "").trim().to_string();
    let s = replace_all(src, fc, |c| {
        format!(
            "extern \"C\" {AS2} {t} __msl_fcinit_{i}_{n}; static {AS2} {t} {n} = __msl_fcinit_{i}_{n};",
            t = ty(&c[1]),
            i = index(&c[3]).unwrap_or_default(),
            n = &c[2]
        )
    });
    let defined = regex!(r"\bis_function_constant_defined\s*\(\s*(\w+)\s*\)");
    for c in defined.captures_iter(&s) {
        r.checked.insert(c[1].to_string());
    }
    let consts = r.constants.clone();
    let mut out = replace_all(&s, defined, |c| match consts.iter().find(|k| k.name == c[1]) {
        Some(k) => format!("metal::__air_is_function_constant_defined(&__msl_fcinit_{}_{})", k.index, k.name),
        None => c[0].to_string(),
    });
    // an argument bound only when a constant is true: Xcode gives each such constant (in order of first
    // use) a predicate the static initializer sets, after the constants, to the constant normalized, and
    // names it in the argument's descriptor: probe q58, 2026-12-21
    for c in regex!(r#"__MSL_ATTR\("msl:function_constant\(\s*(\w+)\s*\)"\)"#).captures_iter(&s) {
        if !c[1].chars().all(|ch| ch.is_ascii_digit()) && !r.predicates.iter().any(|p| p == &c[1]) {
            r.predicates.push(c[1].to_string());
        }
    }
    if !r.predicates.is_empty() {
        out += "\nextern \"C\" unsigned char __msl_fcpred_normalize(unsigned char) __asm__(\"air.normalize_function_constant_predicate.i8\");\n";
        for (k, name) in r.predicates.iter().enumerate() {
            out += &format!("static {AS2} unsigned char __msl_fcpred_{k} = __msl_fcpred_normalize({name});\n");
        }
    }
    Ok(out)
}

/// An integer constant expression of literals (`300 + 22`, `(1 << 4) | 2`), or None.
fn integer_expr(e: &str) -> Option<i64> {
    let toks: Vec<String> = regex!(r"0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|<<|>>|[-+*/%&|^~()]|\S").find_iter(e).map(|m| m.as_str().to_string()).collect();
    // precedence climbing: | ^ & (<< >>) (+ -) (* / %)
    fn bin(t: &[String], i: &mut usize, level: usize) -> Option<i64> {
        const LEVELS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        if level == LEVELS.len() {
            return unary(t, i);
        }
        let mut v = bin(t, i, level + 1)?;
        while let Some(op) = t.get(*i).filter(|o| LEVELS[level].contains(&o.as_str())) {
            let op = op.clone();
            *i += 1;
            let r = bin(t, i, level + 1)?;
            v = match op.as_str() {
                "|" => v | r,
                "^" => v ^ r,
                "&" => v & r,
                "<<" => v.checked_shl(u32::try_from(r).ok()?)?,
                ">>" => v.checked_shr(u32::try_from(r).ok()?)?,
                "+" => v.checked_add(r)?,
                "-" => v.checked_sub(r)?,
                "*" => v.checked_mul(r)?,
                "/" => v.checked_div(r)?,
                _ => v.checked_rem(r)?,
            };
        }
        Some(v)
    }
    fn unary(t: &[String], i: &mut usize) -> Option<i64> {
        let tok = t.get(*i)?.clone();
        *i += 1;
        match tok.as_str() {
            "-" => unary(t, i)?.checked_neg(),
            "+" => unary(t, i),
            "~" => Some(!unary(t, i)?),
            "(" => {
                let v = bin(t, i, 0)?;
                (t.get(*i)? == ")").then(|| *i += 1)?;
                Some(v)
            }
            lit => {
                let digits = lit.trim_end_matches(['u', 'U', 'l', 'L']);
                match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
                    Some(h) => i64::from_str_radix(h, 16).ok(),
                    None if digits.len() > 1 && digits.starts_with('0') => i64::from_str_radix(&digits[1..], 8).ok(),
                    None => digits.parse().ok(),
                }
            }
        }
    }
    let mut i = 0;
    let v = bin(&toks, &mut i, 0)?;
    (i == toks.len()).then_some(v)
}

/// End of the unary expression starting at `i`: unary operators, a primary
/// (identifier, number, parenthesised), then postfix [..] (..) .x ->x.
pub fn operand_end(src: &str, mut i: usize) -> Option<usize> {
    let b = src.as_bytes();
    let n = b.len();
    let skip = |mut i: usize| {
        while i < n && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        i
    };
    i = skip(i);
    while i < n && b"-+!~*&".contains(&b[i]) && !(src[i..].starts_with("++") || src[i..].starts_with("--")) {
        i = skip(i + 1);
    }
    if i < n && b[i] == b'(' {
        let j = balanced(b, i, b'(', b')');
        let k = skip(j);
        // (type) followed by an operand is itself a cast: its operand is part of ours
        if regex!(r"^\(\s*[\w:]+(?:\s*<[^()]*>)?\s*\)$").is_match(&src[i..j]) && k < n && (b[k].is_ascii_alphanumeric() || b[k] == b'_' || b[k] == b'(') {
            return operand_end(src, k);
        }
        i = j;
    } else {
        let m = regex!(r"^(?:(?:::)?[A-Za-z_]\w*(?:::[A-Za-z_]\w*)*|[0-9][\w.]*(?:[eE][-+]?\d+)?\w*)").find(&src[i..])?;
        i += m.end();
    }
    while i < n {
        if b[i] == b'[' {
            i = balanced(b, i, b'[', b']');
        } else if b[i] == b'(' {
            i = balanced(b, i, b'(', b')');
        } else if b[i] == b'.' && i + 1 < n && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') {
            i += 1 + regex!(r"^\w+").find(&src[i + 1..]).unwrap().end();
        } else if src[i..].starts_with("->") {
            i += 2 + regex!(r"^\s*\w+").find(&src[i + 2..]).map(|m| m.end()).unwrap_or(0);
        } else {
            break;
        }
    }
    Some(i)
}

/// MSL's (float4)h converts element by element; clang would reinterpret.
/// (T)expr becomes metal::__vec<T>(expr) (or __mat for matrices).
/// The spans of preprocessed text that come from our own headers (by clang's line markers:
/// `# 1 "<scratch>/include/metal_stdlib"`), which the user's rewrites leave alone.
fn our_header_spans(src: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut open: Option<usize> = None;
    for m in regex!(r#"(?m)^# \d+ "([^"]*)""#).captures_iter(src) {
        let at = m.get(0).unwrap().start();
        let ours = regex!(r"/include/(?:metal_stdlib|__metal_\w+\.h|simd/|TargetConditionals\.h)").is_match(&m[1]);
        match (ours, open) {
            (true, None) => open = Some(at),
            (false, Some(s)) => {
                spans.push((s, at));
                open = None;
            }
            _ => {}
        }
    }
    if let Some(s) = open {
        spans.push((s, src.len()));
    }
    spans
}

fn in_spans(spans: &[(usize, usize)], i: usize) -> bool {
    spans.iter().any(|(s, e)| *s <= i && i < *e)
}

/// `(T) x` where T is a template's type parameter or a typedef's name (`(q4_t) q4[i]`):
/// `metal::__cast<T>(x)`, which converts a vector element by element as MSL does.
fn typed_casts(src: &str) -> String {
    let mut names: BTreeSet<String> = BTreeSet::new();
    // (the typedefs' and aliases' names, which take MSL's vector constructor `T(a, b)` too)
    let mut vectors: BTreeSet<String> = BTreeSet::new();
    // (and those that may be a vector or a class: metal::__construct, which tells them apart)
    let mut dependent: BTreeSet<String> = BTreeSet::new();
    // (names from the user's source only: a type parameter of our headers' can be a user's class)
    let ours = our_header_spans(src);
    for c in regex!(r"\btemplate\s*<([^<>]*)>").captures_iter(src) {
        if in_spans(&ours, c.get(0).unwrap().start()) {
            continue;
        }
        for p in regex!(r"\b(?:typename|class)\s+([A-Za-z_]\w*)").captures_iter(&c[1]) {
            names.insert(p[1].to_string());
        }
    }
    // (a typedef's or alias's name only when it names a vector or a matrix, or a dependent
    // type that may be one: `using q4_t = typename value_type_4<q_t>::type` in llama.cpp)
    let vector = regex!(r"\b(?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|float|bfloat)[234](?:x[234])?\b|ext_vector_type|__vector<|\bmatrix<|\bvec<|\btypename\b|::type\b");
    // (a vector for certain, which takes MSL's vector constructor: not a dependent name, which may be a
    // class, `using loader_a_t = typename ...` in MLX's steel kernels)
    let certain = regex!(r"\b(?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|float|bfloat)[234]\b|ext_vector_type|__vector<|\bvec<");
    for c in regex!(r"\btypedef\s+([^;{}()]*?)\b([A-Za-z_]\w*)\s*;").captures_iter(src) {
        if vector.is_match(&c[1]) && !in_spans(&ours, c.get(0).unwrap().start()) {
            names.insert(c[2].to_string());
            if certain.is_match(&c[1]) && !regex!(r"\btypename\b|::").is_match(&c[1]) {
                vectors.insert(c[2].to_string());
            } else {
                dependent.insert(c[2].to_string());
            }
        }
    }
    for c in regex!(r"\busing\s+([A-Za-z_]\w*)\s*=\s*([^;]*);").captures_iter(src) {
        if vector.is_match(&c[2]) && !in_spans(&ours, c.get(0).unwrap().start()) {
            names.insert(c[1].to_string());
            if certain.is_match(&c[2]) && !regex!(r"\btypename\b|::").is_match(&c[2]) {
                vectors.insert(c[1].to_string());
            } else {
                dependent.insert(c[1].to_string());
            }
        }
    }
    // (MSL's own vector and matrix names have rewrites of their own)
    names.retain(|n| !regex!(r"^(?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|float|bfloat)[234](?:x[234])?$").is_match(n));
    // (a class's own name, defined or declared, is its constructors', never a cast; not `class T`
    // among template parameters)
    for c in regex!(r"\b(?:struct|class|union)\s+([A-Za-z_]\w*)\s*(?:final\s*)?(?:[{;]|:[^:])").captures_iter(src) {
        names.remove(&c[1]);
    }
    if names.is_empty() {
        return src.to_string();
    }
    let b = src.as_bytes();
    let (mut out, mut pos) = (String::new(), 0);
    for c in regex!(r"\(\s*([A-Za-z_]\w*)\s*\)").captures_iter(src) {
        let m = c.get(0).unwrap();
        if m.start() < pos || !names.contains(&c[1]) || in_spans(&ours, m.start()) {
            continue;
        }
        // a cast: followed by an operand, and not a call's or a declaration's parentheses
        let mut k = m.end();
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || !(is_word(b[k]) || b"(!~+-*&.".contains(&b[k])) {
            continue;
        }
        let mut p = m.start();
        while p > 0 && b[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p > 0 && (is_word(b[p - 1]) || b")]>".contains(&b[p - 1])) && !(cast_keyword_before(src, p) && !in_spans(&ours, p)) {
            continue;
        }
        let Some(end) = operand_end(src, m.end()) else { continue };
        out.push_str(&src[pos..m.start()]);
        out.push_str(&format!("metal::__cast<{}>({})", &c[1], src[m.end()..end].trim()));
        pos = end;
    }
    out.push_str(&src[pos..]);
    // and the functional form, `T(x)` with one argument (not a call through a member, a
    // qualified name or a declaration's type)
    let src = out;
    let ours = our_header_spans(&src);
    let b = src.as_bytes();
    let (mut out, mut pos) = (String::new(), 0);
    for c in regex!(r"\b([A-Za-z_]\w*)\(").captures_iter(&src) {
        let m = c.get(0).unwrap();
        if m.start() < pos || !names.contains(&c[1]) || in_spans(&ours, m.start()) {
            continue;
        }
        let mut p = m.start();
        while p > 0 && b[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        // (after a word, a declaration's type: `T f(`; but `return T(x)` is a cast)
        let keyword = regex!(r"\b(?:return|case|else|do|throw)$").is_match(&src[..p]);
        if p > 0 && ((is_word(b[p - 1]) && !keyword) || b".>:~#".contains(&b[p - 1])) {
            continue;
        }
        let open = m.end() - 1;
        let close = balanced(b, open, b'(', b')');
        let inner = &src[open + 1..close - 1];
        let n = split_args(inner).len();
        if inner.trim().is_empty() || (n != 1 && !vectors.contains(&c[1]) && !dependent.contains(&c[1])) {
            continue;
        }
        out.push_str(&src[pos..m.start()]);
        if n == 1 {
            out.push_str(&format!("metal::__cast<{}>({})", &c[1], inner.trim()));
        } else if vectors.contains(&c[1]) {
            out.push_str(&format!("metal::__vec<{}>({})", &c[1], inner.trim()));
        } else {
            // `frag_t(float(a), float(b))` (MLX's quantized.h, frag_t a dependent alias)
            out.push_str(&format!("metal::__construct<{}>({})", &c[1], inner.trim()));
        }
        pos = close;
    }
    out.push_str(&src[pos..]);
    // and the declarations `frag_t a(x, y);` (MLX's quantized.h)
    let mut out = out;
    for (set, ctor) in [(&vectors, "metal::__vec"), (&dependent, "metal::__construct")] {
        if set.is_empty() {
            continue;
        }
        let alts: Vec<String> = set.iter().map(|n| regex::escape(n)).collect();
        let decl = Regex::new(&format!(r"\b({})\s+([A-Za-z_]\w*)\s*\(", alts.join("|"))).unwrap();
        out = direct_init_of(&out, &decl, |t| format!("{ctor}<{t}>"));
    }
    out
}

fn vector_casts(src: &str) -> String {
    let ours = our_header_spans(src);
    let cast = regex!(r"\(\s*((?:metal::)?(?:(?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|bfloat|float)[234](?:x[234])?))\s*\)");
    let b = src.as_bytes();
    let (mut out, mut pos) = (String::new(), 0);
    for c in cast.captures_iter(src) {
        let m = c.get(0).unwrap();
        if m.start() < pos {
            continue;
        }
        // followed by an operand
        let mut k = m.end();
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || !(is_word(b[k]) || b"(!~+-*&.".contains(&b[k])) {
            continue;
        }
        // not a call or a declaration's parameter list
        let mut p = m.start();
        while p > 0 && b[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p > 0 && (is_word(b[p - 1]) || b")]>".contains(&b[p - 1])) && !(cast_keyword_before(src, p) && !in_spans(&ours, p)) {
            continue;
        }
        let Some(end) = operand_end(src, m.end()) else { continue };
        let t = c[1].replace("metal::", "");
        let f = if t.len() >= 3 && t[t.len() - 3..].contains('x') {
            format!("metal::__mat<metal::{t}>")
        } else {
            format!("metal::__vec<{t}>")
        };
        out.push_str(&src[pos..m.start()]);
        out.push_str(&format!("{f}({})", src[m.end()..end].trim()));
        pos = end;
    }
    out.push_str(&src[pos..]);
    out
}

/// For each byte, whether it is in a function body (block scope).
fn block_scope(src: &str) -> Vec<bool> {
    let b = src.as_bytes();
    let mut inside = vec![false; b.len() + 1];
    let mut stack: Vec<bool> = Vec::new();
    for i in 0..b.len() {
        match b[i] {
            b'{' => {
                let parent = *stack.last().unwrap_or(&false);
                // a function's body follows its parameter list (and qualifiers)
                let head = src[..i].trim_end();
                let head = regex!(r"(?:\s*\b(?:const|noexcept|override|mutable|volatile)\b)*$").replace(head, "");
                stack.push(parent || head.ends_with(')'));
            }
            b'}' => {
                stack.pop();
            }
            _ => {}
        }
        inside[i + 1] = *stack.last().unwrap_or(&false);
    }
    inside
}

/// `__vec<T>(a, b, ...)` in a function -> a statement expression putting each
/// argument as it is evaluated, as Xcode builds a vector.
fn lazy_vector_args(src: &str) -> String {
    let scope = block_scope(src);
    let call = regex!(r"metal::__vec<(\w+)>\(");
    let (mut out, mut pos) = (String::new(), 0);
    for c in call.captures_iter(src) {
        let m = c.get(0).unwrap();
        if m.start() < pos {
            continue;
        }
        let open = m.end() - 1;
        let close = balanced(src.as_bytes(), open, b'(', b')');
        let args = split_args(&src[open + 1..close - 1]);
        // a statement expression needs a function body (and isn't constant)
        let stmt_start = src[..m.start()].rfind(|ch: char| ch == ';' || ch == '{' || ch == '}').map_or(0, |x| x + 1);
        if args.len() < 2 || !scope[m.start()] || src[stmt_start..m.start()].contains("constexpr") {
            continue;
        }
        out.push_str(&src[pos..m.start()]);
        // one number literal per element: a constant vector, as Xcode's frontend makes it
        let n: usize = c[1].chars().last().and_then(|d| d.to_digit(10)).unwrap_or(0) as usize;
        if args.len() == n && args.iter().all(|a| regex!(r"^[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?[fFhHuUlL]*$").is_match(a.trim())) {
            let elem = &c[1][..c[1].len() - 1];
            let elems: Vec<String> = args.iter().map(|a| format!("({elem}){}", a.trim())).collect();
            out.push_str(&format!("{}{{{}}}", &c[1], elems.join(", ")));
            pos = close;
            continue;
        }
        // one argument per element: every one a scalar (a vector argument fills two or more), so a braced list,
        // which evaluates them in order and converts each to the element type, with no temporaries (whose allocas
        // change the order SROA promotes the function's other variables in, and so its phis' order)
        if args.len() == n {
            let elem = &c[1][..c[1].len() - 1];
            let elems: Vec<String> = args.iter().map(|a| format!("({elem})({})", lazy_vector_args(a.trim()))).collect();
            out.push_str(&format!("{}{{{}}}", &c[1], elems.join(", ")));
            pos = close;
            continue;
        }
        let puts: String = args.iter().enumerate().map(|(i, a)| format!(" auto __vb{} = __vb{i}.put({});", i + 1, lazy_vector_args(a.trim()))).collect();
        out.push_str(&format!("({{ metal::__vpart<{}, 0> __vb0;{puts} __vb{}.v; }})", &c[1], args.len()));
        pos = close;
    }
    out.push_str(&src[pos..]);
    out
}

// ---------------------------------------------------------------- constexpr samplers

fn half_bits(x: f32) -> u64 {
    // round to nearest even, as numpy/struct 'e' does for these values
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u64;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x7fffff;
    if exp >= 31 {
        return sign | 0x7c00;
    }
    if exp <= 0 {
        return sign; // values here are never subnormal
    }
    let mut h = ((exp as u32) << 10) | (man >> 13);
    let rest = man & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && h & 1 == 1) {
        h += 1;
    }
    sign | h as u64
}

/// The sampler state word Xcode writes (FORMAT.md, "Constexpr samplers").
pub fn sampler_state(args: &str) -> Result<u64, String> {
    let (mut s, mut t, mut r, mut mag, mut min, mut mip, mut coord, mut cmp, mut aniso, mut border) = (1u64, 1u64, 1u64, 0u64, 0u64, 0u64, 0u64, 8u64, 1u64, 0u64);
    let (mut lodmin, mut lodmax) = (0.0f32, 65504.0f32);
    let address = |v: &str| -> Result<u64, String> {
        Ok(match v {
            "clamp_to_zero" | "clamp_to_border" => 0,
            "clamp_to_edge" => 1,
            "repeat" => 2,
            "mirrored_repeat" => 3,
            _ => return Err(format!("unsupported address mode {v}")),
        })
    };
    let filter = |v: &str| -> Result<u64, String> {
        Ok(match v {
            "nearest" => 0,
            "linear" => 1,
            _ => return Err(format!("unsupported filter {v}")),
        })
    };
    for a in split_args(args) {
        let a = regex!(r"\s*::\s*").replace_all(&a.replace("metal::", ""), "::").trim().to_string();
        if let Some(c) = regex!(r"^(\w+)::(\w+)$").captures(&a) {
            let v = &c[2];
            match &c[1] {
                "address" => {
                    s = address(v)?;
                    t = s;
                    r = s;
                }
                "s_address" => s = address(v)?,
                "t_address" => t = address(v)?,
                "r_address" => r = address(v)?,
                "filter" => {
                    mag = filter(v)?;
                    min = mag;
                }
                "mag_filter" => mag = filter(v)?,
                "min_filter" => min = filter(v)?,
                "mip_filter" => {
                    mip = match v {
                        "none" => 0,
                        "nearest" => 1,
                        "linear" => 2,
                        _ => return Err(format!("unsupported mip filter {v}")),
                    }
                }
                "coord" => coord = if v == "pixel" { 1 } else { 0 },
                "compare_func" => {
                    cmp = ["none", "less", "less_equal", "greater", "greater_equal", "equal", "not_equal", "always", "never"]
                        .iter()
                        .position(|x| *x == v)
                        .ok_or_else(|| format!("unsupported compare_func {v}"))? as u64
                }
                "border_color" => {
                    border = ["transparent_black", "opaque_black", "opaque_white"]
                        .iter()
                        .position(|x| *x == v)
                        .ok_or_else(|| format!("unsupported border_color {v}"))? as u64
                }
                k => return Err(format!("unsupported sampler argument {k}")),
            }
        } else if let Some(c) = regex!(r"^max_anisotropy\((\d+)\)$").captures(&a) {
            aniso = c[1].parse().unwrap();
        } else if let Some(c) = regex!(r"^lod_clamp\(([^,]+),([^)]+)\)$").captures(&a) {
            let f = |x: &str| x.trim().trim_end_matches(['f', 'F']).parse::<f32>().map_err(|e| e.to_string());
            lodmin = f(&c[1])?;
            lodmax = f(&c[2])?;
        } else {
            return Err(format!("unsupported sampler argument {a}"));
        }
    }
    Ok(s | t << 3 | r << 6 | mag << 9 | min << 11 | mip << 13 | coord << 15 | cmp << 16 | (aniso - 1) << 20 | half_bits(lodmin) << 24 | half_bits(lodmax) << 40 | border << 56)
}

/// `constexpr sampler s(args);` refers to an address-space-2 state the IR pass defines.
fn samplers(src: &str, air: (u32, u32), out: &mut Vec<u64>) -> Result<String, String> {
    let mut decls = Vec::new();
    let mut err = None;
    let mut one = |c: &Captures| -> String {
        let k = out.len();
        let word = match sampler_state(c.get(2).map(|m| m.as_str()).unwrap_or("")) {
            Ok(w) => w,
            Err(e) => {
                err = Some(e);
                0
            }
        };
        out.push(word);
        decls.push(format!("extern \"C\" {AS2} unsigned long __msl_sampler_{k}{};", if air >= (2, 7) { "[2]" } else { "" }));
        format!("const metal::sampler {} = {{({AS2} _sampler_t *)&__msl_sampler_{k}}};", &c[1])
    };
    let mut s = src.to_string();
    for re in [
        regex!(r"\bconstexpr\s+sampler\s+(\w+)\s*\(((?:[^()]|\([^()]*\))*)\)\s*;"),
        regex!(r"\bconstexpr\s+(?:metal::)?sampler\s+(\w+)\s*=\s*(?:metal::)?sampler\s*\(((?:[^()]|\([^()]*\))*)\)\s*;"),
        regex!(r"\bconstexpr\s+(?:metal::)?sampler\s+(\w+)\s*()(?:\{\s*\})?\s*;"),
    ] {
        s = replace_all(&s, re, &mut one);
    }
    if let Some(e) = err {
        return Err(e);
    }
    if decls.is_empty() {
        Ok(s)
    } else {
        Ok(decls.join("\n") + "\n" + &s)
    }
}

/// A vector or matrix declared with its constructor's arguments (`float4x4 m(s);`) is
/// initialised from the constructor as written (`float4x4 m = float4x4(s);`); a function
/// declaration (parameters a type and a name each, or none) is left alone.
/// MSL's vector constructor spelled `vec<T, N>(...)` (MLX's `vec<AccT, 4>(w4[i])`, a conversion of a
/// half4), as for `float4(...)`.
fn replace_vec_ctors(s: &str) -> String {
    replace_where(
        s,
        regex!(r"\b(?:metal::)?vec\s*<([^<>()]*)>\s*\("),
        // (not a declarator's parentheses, nor a conversion operator's name: `operator vec<T, 2>() const`)
        |s, c| !regex!(r"^\s*[*&]+\s*[A-Za-z_]\w*\s*\)").is_match(&s[c.get(0).unwrap().end()..]) && !s[..c.get(0).unwrap().start()].trim_end().ends_with("operator"),
        |c| format!("metal::__vec<metal::vec<{}>>(", &c[1]),
    )
}

/// Whether `i` is in a function's body: the innermost brace open before it opens a function's
/// body or a block in one (after `)`, `else`, `do`, a trailing return type, or a bare block),
/// not a class, a namespace, an enum or an initializer list.
fn in_function_body(src: &str, i: usize) -> bool {
    let b = src.as_bytes();
    let (mut depth, mut k) = (0i32, i);
    while k > 0 {
        k -= 1;
        match b[k] {
            b'}' => depth += 1,
            b'{' if depth > 0 => depth -= 1,
            b'{' => {
                let head = src[..k].trim_end();
                let h = &head[head.rfind([';', '{', '}']).map_or(0, |j| j + 1)..];
                if regex!(r"\b(?:struct|class|union|enum|namespace)\b").is_match(h) {
                    return false;
                }
                return h.trim().is_empty() || regex!(r"(?:\)\s*(?:const|noexcept|mutable)?|\belse|\bdo|->\s*[\w:<>, *&]+)$").is_match(h);
            }
            _ => {}
        }
    }
    false
}

fn direct_init(src: &str) -> String {
    direct_init_of(src, regex!(r"\b((?:bool|char|uchar|short|ushort|int|uint|long|ulong|half|bfloat|float)[234](?:x[234])?)\s+([A-Za-z_]\w*)\s*\("), |t| {
        if t.contains('x') && t.len() > 3 && t.as_bytes()[t.len() - 2] == b'x' { format!("metal::__mat<metal::{t}>") } else { format!("metal::__vec<{t}>") }
    })
}

/// `T v(args);` for the types `pattern` matches (its groups: the type, the variable) as
/// `T v = ctor(T)(args);`.
fn direct_init_of(src: &str, pattern: &Regex, ctor: impl Fn(&str) -> String) -> String {
    let b = src.as_bytes();
    let (mut out, mut pos) = (String::new(), 0);
    for c in pattern.captures_iter(src) {
        let m = c.get(0).unwrap();
        if m.start() < pos || b"<,:".contains(&before(src, m.start())) || is_word(before(src, m.start())) || c[2].starts_with("__") {
            continue;
        }
        // nor a typedef
        let stmt = src[..m.start()].rfind([';', '{', '}']).map_or(0, |i| i + 1);
        if regex!(r"\btypedef\b").is_match(&src[stmt..m.start()]) {
            continue;
        }
        let open = m.end() - 1;
        let close = balanced(b, open, b'(', b')');
        let args = split_args(&src[open + 1..close - 1]);
        // (`a * b` reads as a parameter `a *b` too: in a function's body it is an expression,
        // `short2 out_offset(simd_group_id * n_outputs, simd_lane_id);` in MLX)
        let declaration = args.iter().all(|a| a.trim().is_empty())
            || args.iter().any(|a| a.contains("[["))
            || args.iter().any(|a| regex!(r"^\s*(?:(?:const|constant|device|thread|threadgroup|volatile)\s+)*[\w:]+(?:<[^()]*>)?\s*[&*]*\s*[A-Za-z_]\w*\s*(?:=.*)?$").is_match(a) && !regex!(r"^\s*[A-Za-z_]\w*\s*$").is_match(a))
                && !in_function_body(src, m.start());
        let after = src[close..].trim_start();
        if declaration || !(after.starts_with(';') || after.starts_with(',')) {
            continue;
        }
        let t = &c[1];
        let f = ctor(t);
        out.push_str(&src[pos..m.start()]);
        out.push_str(&format!("{t} {} = {f}({})", &c[2], &src[open + 1..close - 1]));
        pos = close;
    }
    out.push_str(&src[pos..]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_predicate_constant_gets_its_predicate_in_order_of_first_use() {
        // probe q58: `[[buffer(n), function_constant(c)]]`
        let src = "constant bool a __MSL_ATTR(\"msl:function_constant(0)\");\nconstant bool b __MSL_ATTR(\"msl:function_constant(1)\");\nkernel void k(device float* x __MSL_ATTR(\"msl:function_constant(b)\"), device float* y __MSL_ATTR(\"msl:function_constant( a )\"), device float* z __MSL_ATTR(\"msl:function_constant(b)\")) {}\n";
        let mut r = Rewritten::default();
        let out = function_constants(src, &mut r).unwrap();
        assert_eq!(r.predicates, vec!["b".to_string(), "a".to_string()]);
        assert!(out.contains("__asm__(\"air.normalize_function_constant_predicate.i8\")"), "{out}");
        let (p0, p1) = (out.find("__msl_fcpred_0 = __msl_fcpred_normalize(b);").unwrap(), out.find("__msl_fcpred_1 = __msl_fcpred_normalize(a);").unwrap());
        // after the constants (their static init runs first)
        assert!(out.find("__msl_fcinit_1_b").unwrap() < p0 && p0 < p1, "{out}");
        // none without a predicated argument
        let mut r = Rewritten::default();
        assert!(!function_constants("constant bool a __MSL_ATTR(\"msl:function_constant(0)\");\n", &mut r).unwrap().contains("__msl_fcpred"));
        assert!(r.predicates.is_empty());
    }

    use super::*;

    #[test]
    fn sampler_words_match_xcode() {
        assert_eq!(sampler_state("").unwrap(), 0x7bff0000080049);
        assert_eq!(sampler_state("coord::pixel").unwrap(), 0x7bff0000088049);
        assert_eq!(sampler_state("address::repeat, filter::linear, mip_filter::linear").unwrap(), 34901797601036946);
        assert_eq!(sampler_state("lod_clamp(2.5f, 8.0f)").unwrap(), 0x0048004100080049);
        assert_eq!(sampler_state("max_anisotropy(16)").unwrap(), 34901797616746569);
    }

    #[test]
    fn casts_and_literals() {
        let r = rewrite("float4 a = (float4)h + float2(0.5, 1.0).xyxy; half b = 0.5h;", false, false, (2, 9)).unwrap();
        assert!(r.code.contains("metal::__vec<float4>(h)"), "{}", r.code);
        assert!(r.code.contains("metal::__vec<float2>(0.5f, 1.0f)"), "{}", r.code);
        assert!(r.code.contains("((half)0.5)"), "{}", r.code);
    }

    #[test]
    fn program_scope_constants_are_static() {
        let src = "__msl_constant float k = 2;\nnamespace n { __msl_constant int j = 1; }\nvoid f(__msl_constant float *p) { __msl_constant float *q = p; }\nstatic __msl_constant bool b = true;";
        let out = program_scope_constants(src);
        assert!(out.starts_with("static float k = 2;"));
        assert!(out.contains("namespace n { static int j = 1; }"));
        assert!(out.contains("void f(const float *p) { const float *q = p; }"), "{out}");
        assert!(out.contains("static  bool b = true;"));
    }

    #[test]
    fn vectors_built_in_functions_put_each_argument() {
        let src = "void f(float a, float2 p) { float4 v = metal::__vec<float4>(g(a), p, 1); }\nfloat4 c = metal::__vec<float4>(1, 2, 3, 4);";
        let out = lazy_vector_args(src);
        assert!(out.contains("({ metal::__vpart<float4, 0> __vb0; auto __vb1 = __vb0.put(g(a)); auto __vb2 = __vb1.put(p); auto __vb3 = __vb2.put(1); __vb3.v; })"), "{out}");
        // one argument per element (all scalars): a braced list, each converted, no temporaries
        assert!(lazy_vector_args("void f(float a) { v = metal::__vec<float4>(g(a), a, 0, 1); }").contains("v = float4{(float)(g(a)), (float)(a), (float)(0), (float)(1)};"));
        // number literals alone: a constant
        assert!(lazy_vector_args("void f() { x = metal::__vec<float3>(1.0, 0.0, -1.5f); }").contains("x = float3{(float)1.0, (float)0.0, (float)-1.5f};"));
        assert!(out.contains("float4 c = metal::__vec<float4>(1, 2, 3, 4);"));
    }

    #[test]
    fn an_attribute_right_after_a_name_stays_apart_from_it() {
        let out = attributes("kernel void k(uint3 tgpig[[threadgroup_position_in_grid]], ushort3 t [[thread_position_in_threadgroup]])");
        assert!(out.contains("uint3 tgpig __MSL_ATTR(\"msl:threadgroup_position_in_grid\"),"), "{out}");
        assert!(!direct_init(&out).contains("__vec"), "{out}");
    }

    #[test]
    fn function_constant_indices_are_evaluated() {
        assert_eq!(integer_expr("300 + 22"), Some(322));
        assert_eq!(integer_expr("(1 << 4) | 0x2u"), Some(18));
        assert_eq!(integer_expr("2 * (3 + 4) - 010"), Some(6));
        assert_eq!(integer_expr("kIndex + 1"), None);
        assert_eq!(integer_expr("1 +"), None);
        let mut r = Rewritten::default();
        let out = function_constants("constant int nsg __MSL_ATTR(\"msl:function_constant(300 + 22)\");\n", &mut r).unwrap();
        assert_eq!(r.constants[0].index, 322);
        assert!(out.contains("__msl_fcinit_322_nsg"), "{out}");
        assert!(function_constants("constant int n __MSL_ATTR(\"msl:function_constant(kIndex)\");\n", &mut Rewritten::default()).is_err());
    }

    #[test]
    fn a_static_members_definition_takes_no_static() {
        let out = program_scope_constants("__msl_constant constexpr const float W<6, 3, 8>::wt[8][8];\n__msl_constant float k = 1.0f;\n__msl_constant int j = F::bar;\n");
        assert!(out.contains(" constexpr const float W<6, 3, 8>::wt[8][8];") && !out.contains("static constexpr"), "{out}");
        assert!(out.contains("static float k = 1.0f;") && out.contains("static int j = F::bar;"), "{out}");
    }

    #[test]
    fn a_host_name_instance_may_deduce_its_template_arguments() {
        // MLX's conv.metal: template [[host_name("...")]] [[kernel]] void f(params);
        let src = "template __MSL_ATTR(\"msl:host_name(\\\"unfold_f32\\\")\") __msl_stage_kernel void unfold(const device float *in __MSL_ATTR(\"msl:buffer(0)\"), uint3 gid);";
        let mut inst = Vec::new();
        let out = host_names(src, &mut inst, true);
        assert_eq!((inst.len(), inst[0].args.as_str()), (1, ""), "{out}");
        assert!(out.contains("template void unfold<>(const device float *in"), "{out}");
        assert!(out.contains("static_assert(sizeof(static_cast<void (*)(const device float *in"), "{out}");
    }

    #[test]
    fn a_host_name_instance_may_name_its_type_with_decltype() {
        // MLX's instantiate_kernel: template [[host_name(name)]] [[kernel]] decltype(func<T>) func<T>;
        let src = "template __MSL_ATTR(\"msl:host_name(\\\"block_softmax_f32\\\")\") __msl_stage_kernel decltype(softmax<float>) softmax<float>;";
        let mut inst = Vec::new();
        let out = host_names(src, &mut inst, true);
        assert_eq!(inst.len(), 1, "{out}");
        assert_eq!(inst[0].host_name, "block_softmax_f32");
        assert!(out.contains("template decltype(softmax<float>) softmax<float>;"), "{out}");
    }

    #[test]
    fn array_parameters_in_a_space_are_its_pointers() {
        let src = "T f(uint2 e, __attribute__((address_space(2))) const int64_t strides[2], __msl_constant const int s[3]) {";
        assert_eq!(array_parameters(src), "T f(uint2 e, __attribute__((address_space(2))) const int64_t *strides __MSL_ATTR_VALUE(\"msl:array_count\", (2)), __msl_constant const int *s __MSL_ATTR_VALUE(\"msl:array_count\", (3))) {");
    }

    #[test]
    fn flat_duplicate_partial_specializations_go() {
        let src = "template <typename T>\nstruct P<T*> {\n  using type = T;\n};\ntemplate <typename T>\nstruct P<T*> {\n  using type = T;\n};\n";
        assert_eq!(flat_duplicates(src).matches("struct P<T*>").count(), 1);
    }

    #[test]
    fn flat_duplicates_are_definitions_not_statements() {
        // MLX's complex.h: one signature defined again once spaces are flat; the later one goes
        let src = "struct C {\n  C() : a(0) {}\n  C() : a(0) {}\n};\nT& operator+=(T& a, T b) { return a; }\nT& operator+=(T& a, T b) { return a; }\n";
        let out = flat_duplicates(src);
        assert_eq!(out.matches("C() : a(0) {}").count(), 1, "{out}");
        assert_eq!(out.matches("operator+=").count(), 1, "{out}");
        // llama.cpp's norm.metal: the same `if` twice in a function body stays
        let body = "void k(int f) {\n  if (f) {\n    x();\n  } else {\n    y();\n  }\n  if (f) {\n    x();\n  } else {\n    y();\n  }\n}\n";
        assert_eq!(flat_duplicates(body), body);
    }

    #[test]
    fn a_threadgroup_local_after_a_line_marker_is_a_static() {
        let code = threadgroup_locals("void k() {\n  int a = 1;\n# 323 \"fft.h\"\n  __msl_threadgroup float2 shared_in[256];\n}\n", false);
        assert!(code.contains("static __attribute__((section(\"msl.threadgroup\"))) float2 shared_in[256];"), "{code}");
    }

    #[test]
    fn threadgroup_locals_are_statics() {
        let tg = "__attribute__((address_space(3)))";
        let ast = threadgroup_locals(&format!("void k({tg} float *p) {{\n    {tg} float shmem[N];\n    {tg} uint hits;\n    {tg} float *q = p;\n}}\n"), true);
        assert!(ast.contains(&format!("{{\n    static {tg} float shmem[N];\n    static {tg} uint hits;\n    {tg} float *q = p;")), "{ast}");
        let code = threadgroup_locals("void k(__msl_threadgroup float *p) {\n    __msl_threadgroup float shmem[N];\n    __msl_threadgroup half4 sq4 [8];\n    __msl_threadgroup float4 *w = (__msl_threadgroup float4 *) shmem;\n}\n", false);
        assert_eq!(code, "void k(float *p) {\n    static __attribute__((section(\"msl.threadgroup\"))) float shmem[N];\n    static __attribute__((section(\"msl.threadgroup\"))) half4 sq4 [8];\n    float4 *w = (float4 *) shmem;\n}\n");
        assert!(attributes("float *p [[__msl_threadgroup(0)]]").contains("msl:threadgroup(0)"));
    }

    #[test]
    fn a_host_name_built_from_adjacent_literals_is_one_name() {
        let out = attributes("template [[host_name(\"k_\" \"q4_0\"  \"_f32\")]] kernel f_t f<1>;");
        assert!(out.contains(r#"__MSL_ATTR("msl:host_name(\"k_q4_0_f32\")")"#), "{out}");
        assert_eq!(joined_literals(r#"a("x\"" "y", "z")"#), r#"a("x\"y", "z")"#);
    }

    #[test]
    fn a_stage_among_other_attributes_stays_a_stage() {
        let out = attributes("template <int WM> [[__msl_stage_kernel, max_total_threads_per_threadgroup(WM * 32)]] void k(device float *o)");
        assert!(out.contains(r#"__msl_stage_kernel __MSL_ATTR_VALUE("msl:max_total_threads_per_threadgroup", WM * 32) void k"#), "{out}");
    }

    #[test]
    fn a_class_name_or_a_header_template_parameter_is_no_cast() {
        // a type parameter named S in our headers, a user's class S with a vector constructor
        let src = "# 1 \"/x/include/metal_stdlib\" 1\ntemplate <class S> S h(S x);\n# 2 \"k.metal\" 2\nstruct S { float4 v; S(float4 x) : v(x) {} };\ntemplate <typename T> T g(float4 a) { T r = T(a.x); return r + (T) a.y; }\ntemplate <typename T> T k(float a) { return T(a); }\n";
        let out = typed_casts(src);
        assert!(out.contains("S(float4 x) : v(x)"), "{out}");
        assert!(out.contains("T r = metal::__cast<T>(a.x); return r + metal::__cast<T>(a.y);"), "{out}");
        assert!(out.contains("{ return metal::__cast<T>(a); }"), "{out}");
    }

    #[test]
    fn a_product_in_a_function_body_is_an_argument_not_a_parameter() {
        let out = direct_init("short2 g(a * b);\nvoid f() { short2 o(a * b, c); }");
        assert!(out.contains("void f() { short2 o = metal::__vec<short2>(a * b, c); }"), "{out}");
        assert!(out.contains("short2 g(a * b);"), "{out}");
    }

    #[test]
    fn vec_of_t_constructs_but_names_no_conversion_operator() {
        let out = replace_vec_ctors("struct C { operator vec<T, 2>() const { return vec<T, 2>(a, b); } };");
        assert!(out.contains("operator vec<T, 2>() const { return metal::__vec<metal::vec<T, 2>>(a, b); }"), "{out}");
    }

    #[test]
    fn a_dependent_alias_constructs_whatever_it_names() {
        // MLX's steel kernels: `using loader_a_t = typename gemm_kernel::loader_a_t;` names a class
        let out = typed_casts("template <typename T> struct G { using loader_a_t = typename T::loader_a_t; void f() { loader_a_t loader_a(a, b, c); x = loader_a_t(a, b); } };");
        assert!(out.contains("loader_a_t loader_a = metal::__construct<loader_a_t>(a, b, c);"), "{out}");
        assert!(out.contains("x = metal::__construct<loader_a_t>(a, b);"), "{out}");
    }

    #[test]
    fn a_vector_typedef_takes_several_arguments() {
        let out = typed_casts("typedef vec<float, 2> frag_t;\nvoid f() { x = frag_t(a, b); y = frag_t(a); frag_t z(a, b); }");
        assert!(out.contains("x = metal::__vec<frag_t>(a, b); y = metal::__cast<frag_t>(a); frag_t z = metal::__vec<frag_t>(a, b);"), "{out}");
    }

    #[test]
    fn a_static_constexpr_function_constant() {
        let out = function_constants("static __msl_constant constexpr const bool inv_ __MSL_ATTR(\"msl:function_constant(0)\");\n", &mut Rewritten::default()).unwrap();
        assert!(out.contains(" bool __msl_fcinit_0_inv_;") && !out.contains("const bool") && !out.contains("static __msl_constant") && !out.contains("constexpr"), "{out}");
        // as the AST pass has it: the address space an attribute, after `static`
        let ast = function_constants("static __attribute__((address_space(2))) constexpr const bool inv_ __MSL_ATTR(\"msl:function_constant(0)\");\n", &mut Rewritten::default()).unwrap();
        assert!(ast.contains("extern \"C\" __attribute__((address_space(2))) bool __msl_fcinit_0_inv_;"), "{ast}");
    }

    #[test]
    fn declarations_with_constructor_arguments() {
        let out = direct_init("float4x4 m(s);\nfloat2x2 n(s, 1, 2, s), k;\nfloat4 v(1.0f);\nfloat4x4 helper(float4x4 a, float4x4 b);\nfloat4 f();\ntypedef float float2 __attribute__((ext_vector_type(2)));");
        assert!(out.contains("float4x4 m = metal::__mat<metal::float4x4>(s);"), "{out}");
        assert!(out.contains("float2x2 n = metal::__mat<metal::float2x2>(s, 1, 2, s), k;"), "{out}");
        assert!(out.contains("float4 v = metal::__vec<float4>(1.0f);"), "{out}");
        assert!(out.contains("float4x4 helper(float4x4 a, float4x4 b);"), "{out}");
        assert!(out.contains("float4 f();"), "{out}");
        assert!(out.contains("typedef float float2 __attribute__((ext_vector_type(2)));"), "{out}");
    }

}

/// A member function's address-space qualifier (`complex_t() thread : ...`, MLX's
/// complex.h; the preprocessor made `threadgroup` and `constant` markers, `thread`
/// and `device` nothing): dropped; a definition qualified for another space beside
/// the same signature's `thread` one is left out, and so is a second unqualified
/// definition of one signature in a class (the `device` twin), as codegen is flat
/// and one definition serves.
fn member_address_spaces(src: &str) -> String {
    // (the name: a function's, or a conversion operator's `operator vec<T, 2>`)
    // (parameters may hold parentheses three deep: `__attribute__((address_space(2))) char *`)
    let q = regex!(r"\b(operator\s+[^(){};]*?|[A-Za-z_]\w*)\s*\(((?:[^()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))*)\)\s*(const\s+)?(__msl_threadgroup|__msl_device|__msl_constant|__attribute__\(\(address_space\(\d\)\)\)|__attribute__\(\(noderef\)\))(\s*)(:|\{|const\b|;)");
    if !q.is_match(src) {
        return src.to_string();
    }
    let b = src.as_bytes();
    // the definition around a signature's end: from the start of its line (or its template
    // header's) to its closing brace
    let definition = |sig_start: usize, after: usize| -> Option<(usize, usize)> {
        let mut start = src[..sig_start].rfind(['\n', ';', '}', '{']).map_or(0, |i| i + 1);
        let mut p = start;
        while p > 0 && b[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p > 0 && b[p - 1] == b'>' {
            let (mut qq, mut d) = (p, 0i32);
            while qq > 0 {
                qq -= 1;
                match b[qq] {
                    b'>' => d += 1,
                    b'<' => {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let head = src[..qq].trim_end();
            if d == 0 && head.ends_with("template") {
                let t = head.len() - "template".len();
                start = src[..t].rfind(['\n', ';', '}', '{']).map_or(0, |i| i + 1).min(t);
            }
        }
        let open = src[after..].find('{').map(|i| after + i)?;
        if src[after..open].contains(';') {
            return None;
        }
        let close = balanced(b, open, b'{', b'}');
        let mut end = close;
        while end < b.len() && (b[end] == b';' || b[end] == b' ') {
            end += 1;
        }
        Some((start, end))
    };
    let mut drop: Vec<(usize, usize)> = Vec::new();
    for c in q.captures_iter(src) {
        if &c[4] == "__attribute__((noderef))" {
            continue;
        }
        let sig = format!(
            r"\b{}\s*\({}\)\s*{}(?:__attribute__\(\(noderef\)\)\s*)?(:|\{{|;)",
            regex::escape(c[1].trim()).replace(r"\ ", r"\s+"),
            regex::escape(c[2].trim()),
            if c.get(3).is_some() { r"const\s*" } else { "" }
        );
        let twin = Regex::new(&sig).unwrap();
        if !twin.is_match(src) {
            continue;
        }
        if let Some(r) = definition(c.get(0).unwrap().start(), c.get(5).unwrap().start()) {
            drop.push(r);
        }
        // the enclosing class body, for a second unqualified definition of the signature
        let (mut at, mut d) = (c.get(0).unwrap().start(), 0i32);
        let mut body_start = None;
        while at > 0 {
            at -= 1;
            match b[at] {
                b'}' => d += 1,
                b'{' => {
                    if d == 0 {
                        body_start = Some(at);
                        break;
                    }
                    d -= 1;
                }
                _ => {}
            }
        }
        if let Some(bs) = body_start {
            let be = balanced(b, bs, b'{', b'}');
            let mut first = true;
            for t in twin.captures_iter(&src[bs..be]) {
                if first {
                    first = false;
                    continue;
                }
                let m = t.get(0).unwrap();
                if let Some(r) = definition(bs + m.start(), bs + t.get(1).unwrap().start()) {
                    drop.push(r);
                }
            }
        }
    }
    drop.sort();
    drop.dedup();
    let mut out = String::new();
    let mut pos = 0;
    for (s0, e0) in drop {
        if s0 < pos {
            continue;
        }
        out.push_str(&src[pos..s0]);
        pos = e0;
    }
    out.push_str(&src[pos..]);
    replace_all(&out, q, |c| format!("{}({}) {}{}{}", &c[1], &c[2], c.get(3).map_or("", |m| m.as_str()), &c[5], &c[6]))
}

/// In codegen, where `thread` and `device` are nothing and `threadgroup` resolves to nothing in a
/// signature, functions overloaded by their parameters' address spaces (MLX's complex.h: `operator+=`
/// on `thread`, `threadgroup` and `device complex_t<T>&`) become one signature defined several times.
/// Valid MSL has no other way to define one signature twice, so the later definitions go (codegen is
/// flat; one serves). The AST pass, which keeps the spaces, sees them all.
fn flat_duplicates(src: &str) -> String {
    let b = src.as_bytes();
    let mut drop: Vec<(usize, usize)> = Vec::new();
    // (enclosing scope's opening brace, normalised head) seen
    let mut seen: std::collections::HashSet<(usize, String)> = std::collections::HashSet::new();
    // (opening brace, whether it opens a function body: nothing inside one is a definition we drop)
    let mut scopes: Vec<(usize, bool)> = vec![(usize::MAX, false)];
    let mut decl_start = 0usize;
    let mut i = 0usize;
    let mut in_str: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' | b'\'' => in_str = Some(c),
            b';' => decl_start = i + 1,
            b'}' => {
                scopes.pop();
                decl_start = i + 1;
            }
            b'{' => {
                let head = &src[decl_start..i];
                let trimmed = head.trim_end();
                // a function body: its head ends with the parameter list (and maybe const or a
                // constructor's initializers), not an `=` or a type's name
                let control = regex!(r"^(?:if|else|for|while|do|switch|catch|try)\b|\b(?:if|for|while|switch|catch)\s*\(").is_match(trimmed.trim_start());
                let is_fn = !control
                    && ((trimmed.ends_with(')') || trimmed.ends_with("const") || regex!(r"\)\s*(?:const\s*)?:[^;{}]*\)$").is_match(trimmed)) && !trimmed.contains('=')
                        || regex!(r"\boperator\b").is_match(trimmed) && trimmed.ends_with(')'));
                let in_body = scopes.iter().any(|s| s.1);
                // (a class template's partial specialization: `template <...> struct X<T *>`)
                let is_spec = !in_body && regex!(r"^template\s*<[^{};]*>\s*(?:struct|class)\s+[A-Za-z_]\w*\s*<").is_match(trimmed.trim());
                if is_spec {
                    let key = (scopes.last().unwrap().0, regex!(r"\s*([<>(),*&\[\]])\s*").replace_all(&regex!(r"\s+").replace_all(trimmed.trim(), " "), "$1").to_string());
                    if !seen.insert(key) {
                        let end = balanced(b, i, b'{', b'}');
                        let mut e = end;
                        while e < b.len() && (b[e] == b';' || b[e] == b' ') {
                            e += 1;
                        }
                        drop.push((decl_start, e));
                        i = e;
                        decl_start = e;
                        continue;
                    }
                }
                if is_fn && !in_body && regex!(r"\(").is_match(trimmed) {
                    let key = (scopes.last().unwrap().0, regex!(r"\s*([<>(),*&\[\]])\s*").replace_all(&regex!(r"\s+").replace_all(trimmed.trim(), " "), "$1").to_string());
                    if !seen.insert(key) {
                        let end = balanced(b, i, b'{', b'}');
                        let mut e = end;
                        while e < b.len() && (b[e] == b';' || b[e] == b' ') {
                            e += 1;
                        }
                        drop.push((decl_start, e));
                        i = e;
                        decl_start = e;
                        continue;
                    }
                }
                scopes.push((i, is_fn || in_body || control));
                decl_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if drop.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut pos = 0;
    for (s0, e0) in drop {
        out.push_str(&src[pos..s0]);
        // (lines kept, for clang's line numbers)
        out.push_str(&"\n".repeat(src[s0..e0].matches('\n').count()));
        pos = e0;
    }
    out.push_str(&src[pos..]);
    out
}

/// A parameter declared as an array in an address space (MLX's `constant const int64_t strides[3]`)
/// is that space's pointer, as a C array parameter is its element's pointer; clang won't take the
/// space on the array itself, so it is written as the pointer.
fn array_parameters(src: &str) -> String {
    let re = regex!(r"([(,]\s*)((?:const\s+)?(?:__attribute__\(\(address_space\(\d\)\)\)|__msl_constant|__msl_threadgroup)\s+(?:const\s+)?[A-Za-z_][\w:]*(?:<[^<>()]*>)?)\s+([A-Za-z_]\w*)\s*\[([^\[\]]*)\](\s*[,)])");
    // (again until none is left: a match takes the comma the next parameter starts after)
    let mut s = src.to_string();
    loop {
        // (its element count kept, for the AST pass, as an annotation clang evaluates: a template's too)
        let n = re
            .replace_all(&s, |c: &Captures| {
                let count = if c[4].trim().is_empty() { String::new() } else { format!(" __MSL_ATTR_VALUE(\"msl:array_count\", ({}))", c[4].trim()) };
                format!("{}{} *{}{count}{}", &c[1], &c[2], &c[3], &c[5])
            })
            .to_string();
        if n == s {
            return n;
        }
        s = n;
    }
}
