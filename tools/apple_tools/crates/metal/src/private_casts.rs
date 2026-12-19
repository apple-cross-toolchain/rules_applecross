//! A check of our output's address spaces: no `addrspacecast` from a pointer in no address space (thread memory)
//! to device (1) or threadgroup (3) memory, which Xcode's output never has. Such a cast once read and wrote the wrong
//! memory: instances of a template that differ only in an address space given another's parameter, and a thread
//! pointer to device pointers taken for a device one (ported-tools 0.0.78 to 0.0.170). The `metal-private-casts`
//! binary runs it over a corpus gate's output.

use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

static CAST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"addrspacecast \(?([^,()]*?)\* ([%@][\w.$]+) to [^,()]*? addrspace\([13]\)\*").unwrap());
static DEFINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^define [^@]*@("?[^ (]+)\("#).unwrap());
static VALUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"%[\w.]+").unwrap());

/// Each such cast in a disassembled module, by its function and the cast with its values named `%v`, with its count.
pub fn casts(ir: &str) -> BTreeMap<(String, String), usize> {
    let mut out = BTreeMap::new();
    let mut function = String::new();
    for line in ir.lines() {
        if let Some(c) = DEFINE.captures(line) {
            function = c[1].to_string();
        }
        for c in CAST.captures_iter(line) {
            // (a pointer already in an address space is no thread pointer)
            if !c[1].contains("addrspace(") {
                *out.entry((function.clone(), VALUE.replace_all(&c[0], "%v").to_string())).or_insert(0) += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_pointer_cast_to_threadgroup_or_device_memory_is_found() {
        let ir = "define void @k() {\n  %a = alloca float\n  %q = addrspacecast float* %a to float addrspace(3)*\n  %r = addrspacecast float* %a to float addrspace(1)*\n  ret void\n}\n";
        let c = casts(ir);
        assert_eq!(c.get(&("k".to_string(), "addrspacecast float* %v to float addrspace(3)*".to_string())), Some(&1));
        assert_eq!(c.get(&("k".to_string(), "addrspacecast float* %v to float addrspace(1)*".to_string())), Some(&1));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn casts_from_a_space_to_flat_or_constant_are_not() {
        // device to flat (inference's, legitimate), constant (2), and a constant expression from threadgroup
        let ir = "define void @k(float addrspace(1)* %p) {\n  %q = addrspacecast float addrspace(1)* %p to float*\n  %r = addrspacecast float* %q to float addrspace(2)*\n  store float* addrspacecast (float addrspace(3)* @g to float*), float** %s\n  ret void\n}\n";
        assert!(casts(ir).is_empty());
    }

    #[test]
    fn a_constant_expression_from_a_thread_global_is_found() {
        let ir = "define void @k() {\n  store float addrspace(1)* addrspacecast (float* @t to float addrspace(1)*), float addrspace(1)** %s\n  ret void\n}\n";
        assert_eq!(casts(ir).values().sum::<usize>(), 1);
    }
}
