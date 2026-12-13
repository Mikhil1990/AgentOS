//! agentos-eval: evaluation harness for the AgentOS test cases (D49).
//!
//! Usage (from the repo root):
//!   agentos-eval load [--dump DIR] [case.yaml ...]   read cases (default: every file in training/tests/v0/);
//!                                                     --dump writes each loaded case back as YAML into DIR
//!   agentos-eval render [--format a|b] case.yaml ...  print the prompt and the expected transcript of the first path

mod case;
mod render;
mod vocab;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const CASE_DIR: &str = "training/tests/v0";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("load") => cmd_load(&args[1..]),
        Some("render") => cmd_render(&args[1..]),
        _ => {
            eprintln!("usage: agentos-eval load [--dump DIR] [case.yaml ...]\n       agentos-eval render [--format a|b] case.yaml ...");
            ExitCode::from(2)
        }
    }
}

fn cmd_load(args: &[String]) -> ExitCode {
    let (dump, files) = match args {
        [flag, dir, rest @ ..] if flag == "--dump" => (Some(PathBuf::from(dir)), rest),
        _ => (None, args),
    };
    let files = match case::case_files(files, Path::new(CASE_DIR)) {
        Ok(f) if !f.is_empty() => f,
        Ok(_) => {
            eprintln!("no case files found");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = 0;
    for path in &files {
        let loaded = case::load(path).and_then(|c| match &dump {
            Some(dir) => write_dump(dir, &c),
            None => Ok(()),
        });
        if let Err(e) = loaded {
            failed += 1;
            println!("FAIL {e}");
        }
    }
    println!("{} of {} cases load", files.len() - failed, files.len());
    if failed > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn write_dump(dir: &Path, c: &case::Case) -> Result<(), String> {
    let yaml = serde_saphyr::to_string(c).map_err(|e| format!("{}: {e}", c.id))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let out = dir.join(format!("{}.yaml", c.id));
    std::fs::write(&out, yaml).map_err(|e| format!("{}: {e}", out.display()))
}

fn cmd_render(args: &[String]) -> ExitCode {
    let (fmt, files) = match args {
        [flag, f, rest @ ..] if flag == "--format" => match f.as_str() {
            "a" => (render::Format::A, rest),
            "b" => (render::Format::B, rest),
            _ => {
                eprintln!("--format must be a or b");
                return ExitCode::from(2);
            }
        },
        _ => (render::Format::A, args),
    };
    if files.is_empty() {
        eprintln!("render needs one or more case files");
        return ExitCode::from(2);
    }
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for f in files {
        let out = case::load(Path::new(f)).and_then(|c| {
            let p = render::prompt(&c, &vocab, fmt).map_err(|e| format!("{}: {e}", c.id))?;
            let t = render::transcript(&c, &vocab, fmt).map_err(|e| format!("{}: {e}", c.id))?;
            Ok(format!("=== {} (format {:?})\n{p}\n\n--- transcript ---\n{t}\n", c.id, fmt))
        });
        match out {
            Ok(s) => println!("{s}"),
            Err(e) => {
                failed = true;
                eprintln!("FAIL {e}");
            }
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
