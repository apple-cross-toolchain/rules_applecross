//! `pngcrush -q -iphone -f 0 -rem text IN OUT`, as rules_apple runs Xcode's
//! for an iOS bundle's PNGs (copypng), byte for byte Xcode's
//! (docs/clean-room/pngcrush.md). PNGs whose conversion isn't established are
//! refused, or copied as they are with `--config=relax_pngcrush`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: pngcrush: {e}");
            ExitCode::FAILURE
        }
    }
}

fn relaxed() -> bool {
    std::env::var("RULES_APPLECROSS_RELAX_PNGCRUSH").is_ok_and(|v| v == "1")
        || std::env::var("RULES_APPLECROSS_RESOURCE_OUTPUT_MODE").is_ok_and(|v| v == "relaxed")
}

fn run(args: &[String]) -> Result<(), String> {
    let (input, output) = match args {
        [q, iphone, f, zero, rem, text, input, output]
            if [q, iphone, f, zero, rem, text].map(String::as_str) == ["-q", "-iphone", "-f", "0", "-rem", "text"] =>
        {
            (input, output)
        }
        _ => return Err(format!("only `pngcrush -q -iphone -f 0 -rem text IN OUT`, rules_apple's copypng, is supported, not {args:?}")),
    };
    let data = std::fs::read(input).map_err(|e| format!("{input}: {e}"))?;
    let out = match pngcrush::iphone(&data, pngcrush::Text::Removed) {
        Ok(out) => out,
        Err(reason) if relaxed() => {
            eprintln!("note: {input}: {reason}; copied as it is (--config=relax_pngcrush)");
            data
        }
        Err(reason) => return Err(format!("{input}: {reason}; --config=relax_pngcrush copies such PNGs as they are")),
    };
    std::fs::write(output, out).map_err(|e| format!("{output}: {e}"))
}
