//! `metal-private-casts --llvm-dis PATH DIR...`: over a corpus gate's output (DIR/<target>/<source>/out.air), every
//! addrspacecast of a thread pointer to device or threadgroup memory (`metal::private_casts`), printed with its target,
//! source and function. Exit 1 if there's any: Xcode's output never has one.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn airs(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            airs(&p, out)?;
        } else if p.file_name().is_some_and(|n| n == "out.air") {
            out.push(p);
        }
    }
    Ok(())
}

fn run(args: Vec<String>) -> Result<usize, String> {
    let (mut llvm_dis, mut dirs) = (None, Vec::new());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--llvm-dis" => llvm_dis = it.next(),
            _ => dirs.push(PathBuf::from(a)),
        }
    }
    let llvm_dis = llvm_dis.ok_or("usage: metal-private-casts --llvm-dis PATH DIR...")?;
    if dirs.is_empty() {
        return Err("usage: metal-private-casts --llvm-dis PATH DIR...".into());
    }
    let mut bad = 0;
    for d in &dirs {
        let mut targets: Vec<_> = std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        targets.sort_by_key(|e| e.path());
        for t in targets.iter().map(|e| e.path()).filter(|p| p.is_dir()) {
            let mut found = Vec::new();
            airs(&t, &mut found).map_err(|e| format!("{}: {e}", t.display()))?;
            for air in found {
                let out = Command::new(&llvm_dis).arg(&air).args(["-o", "-"]).output().map_err(|e| format!("{llvm_dis}: {e}"))?;
                if !out.status.success() {
                    return Err(format!("{llvm_dis} {}: {}", air.display(), String::from_utf8_lossy(&out.stderr)));
                }
                let source = air.parent().unwrap().strip_prefix(&t).unwrap().display().to_string();
                let target = t.file_name().unwrap().to_string_lossy().to_string();
                for ((function, cast), n) in metal::private_casts::casts(&String::from_utf8_lossy(&out.stdout)) {
                    println!("{target}\t{source}\t{function}\t{cast}\t{n}");
                    bad += n;
                }
            }
        }
    }
    println!("{bad} casts of a thread pointer to device or threadgroup memory");
    Ok(bad)
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: metal-private-casts: {e}");
            ExitCode::from(2)
        }
    }
}
