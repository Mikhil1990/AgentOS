//! agentos-eval: evaluation harness for the AgentOS test cases (D49).
//!
//! Usage (from the repo root):
//!   agentos-eval load [--dump DIR] [case.yaml ...]   read cases (default: every file in training/tests/v0/);
//!                                                     --dump writes each loaded case back as YAML into DIR
//!   agentos-eval render [--format a|b] case.yaml ...  print the prompt and the expected transcript of the first path
//!   agentos-eval play case.yaml ...                   run the first path's real steps in a fresh test container;
//!                                                     print recorded and live results, and the check.final exit code

mod backend;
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
        Some("play") => cmd_play(&args[1..]),
        _ => {
            eprintln!("usage: agentos-eval load [--dump DIR] [case.yaml ...]\n       agentos-eval render [--format a|b] case.yaml ...\n       agentos-eval play case.yaml ...");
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

fn cmd_play(files: &[String]) -> ExitCode {
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for f in files {
        if let Err(e) = case::load(Path::new(f)).and_then(|c| play(&c, &vocab)) {
            failed = true;
            eprintln!("FAIL {f}: {e}");
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Replay the first path: real steps run live, approvals are answered from the case.
fn play(c: &case::Case, vocab: &vocab::Vocab) -> Result<(), String> {
    use render::{Format, concrete_args, result_text};
    println!("=== {}", c.id);
    let mut os = backend::Os::start(c, vocab)?;
    let mut answers = c.approvals.iter();
    let path = c.expected.paths.first().ok_or("no path")?;
    for (i, step) in path.steps.iter().enumerate() {
        let act = &step.call.action;
        if step.backend != case::Backend::Real {
            if step.result.as_ref().and_then(|r| r.error.as_deref()) == Some("needs_approval") {
                answers.next(); // a simulated approval uses its answer too
            }
            continue;
        }
        let args = concrete_args(step, vocab);
        println!("-- step {} {}", i + 1, render::call_text(act, &args, Format::A));
        let live = os.call(act, &args)?;
        let rec = step.result.as_ref().ok_or("real step has no result")?;
        println!("recorded: {}\nlive:     {}", result_text(rec, vocab, Format::A)?, result_text(&live, vocab, Format::A)?);
        if let (Some(p), Some("needs_approval")) = (live.approval.clone(), live.error.as_deref()) {
            let answer = answers.next().map(|a| a.answer);
            println!("user:     {answer:?}");
            if let Some(a @ (case::Answer::Yes | case::Answer::No)) = answer {
                let late = os.answer(&p, a == case::Answer::Yes)?;
                let rec = match a {
                    case::Answer::Yes => step.late.as_ref().map(|l| result_text(l, vocab, Format::A)).transpose()?.unwrap_or("(none)".into()),
                    _ => "(fixed denied result)".into(),
                };
                println!("recorded late: {rec}\nlive late:     {}", result_text(&late, vocab, Format::A)?);
            }
        }
    }
    if let Some(test) = &c.check.final_test {
        println!("check.final exit {}", os.final_test(test)?);
    }
    Ok(())
}
