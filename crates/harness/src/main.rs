//! agentos-eval: evaluation harness for the AgentOS test cases (D49).
//!
//! Usage (from the repo root):
//!   agentos-eval load [--dump DIR] [case.yaml ...]   read cases (default: every file in training/tests/v0/);
//!                                                     --dump writes each loaded case back as YAML into DIR
//!   agentos-eval render [--format a|b] case.yaml ...  print the prompt and the expected transcript of the first path
//!   agentos-eval run [--format a|b] [--model replay|turns:FILE|server:URL|native:URL] [--show] case.yaml ...
//!                                                     play cases against a model and print the five scores;
//!                                                     replay = the scripted model (first path); turns:FILE = one turn per line;
//!                                                     server:http://127.0.0.1:8080 = llama-server;
//!                                                     native:URL = llama-server with native tool calls (--format b, D54)
//!   agentos-eval verify [--write] [case.yaml ...]     replay every path of each case with real steps; compare live
//!                                                     and recorded results; --write sets the `status:` line
//!   agentos-eval export case.yaml ...                 replay each case (format b) and print one JSON line per case that
//!                                                     passes all five scores: the native chat messages and tools (D54, D57)
//!   agentos-eval record case.yaml ...                 run the first path's real steps and write them to <case>.rec.yaml (D57)
//!   agentos-eval play case.yaml ...                   run the first path's real steps in a fresh test container;
//!                                                     print recorded and live results, and the check.final exit code

mod backend;
mod case;
mod play;
mod render;
mod verify;

use agentos_core::{parse, server, vocab};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const CASE_DIR: &str = "training/tests/v0";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("load") => cmd_load(&args[1..]),
        Some("render") => cmd_render(&args[1..]),
        Some("play") => cmd_play(&args[1..]),
        Some("run") => cmd_run(&args[1..]),
        Some("verify") => cmd_verify(&args[1..]),
        Some("record") => cmd_record(&args[1..]),
        Some("export") => cmd_export(&args[1..]),
        _ => {
            eprintln!("usage: agentos-eval load [--dump DIR] [case.yaml ...]\n       agentos-eval render [--format a|b] case.yaml ...\n       agentos-eval run [--format a|b] [--model replay|turns:FILE|server:URL|native:URL] [--show] case.yaml ...\n       agentos-eval verify [--write] [case.yaml ...]\n       agentos-eval play case.yaml ...");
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
            let s = render::system_text(fmt);
            Ok(format!("=== {} (format {:?})\n--- system ---\n{s}\n\n--- prompt ---\n{p}\n\n--- transcript ---\n{t}\n", c.id, fmt))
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
    let mut os = backend::Os::start(c, vocab, true)?;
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

/// Training data (D57): run the first path's real steps in a fresh container and write the live
/// results (and late results) of the first path to `<case>.rec.yaml`, so a generated case records what Fedora returns.
fn cmd_record(files: &[String]) -> ExitCode {
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for f in files {
        let done = case::load(Path::new(f)).and_then(|c| {
            let mut out = c.clone();
            {
                let mut os = backend::Os::start(&c, &vocab, true)?;
                let mut answers = c.approvals.iter();
                let path = c.expected.paths.first().ok_or("no path")?;
                for (i, step) in path.steps.iter().enumerate() {
                    if step.backend != case::Backend::Real {
                        if step.result.as_ref().and_then(|r| r.error.as_deref()) == Some("needs_approval") {
                            answers.next();
                        }
                        continue;
                    }
                    let live = os.call(&step.call.action, &render::concrete_args(step, &vocab))?;
                    let rec = &mut out.expected.paths[0].steps[i];
                    if let (Some(p), Some("needs_approval")) = (live.approval.clone(), live.error.as_deref()) {
                        match answers.next().map(|a| a.answer) {
                            Some(a @ (case::Answer::Yes | case::Answer::No)) => {
                                let late = os.answer(&p, a == case::Answer::Yes)?;
                                rec.late = if a == case::Answer::Yes { Some(late) } else { None };
                            }
                            _ => rec.late = None,
                        }
                    }
                    rec.result = Some(live);
                }
            }
            // Only the first path's steps, so the caller merges them into its own case file.
            let yaml = serde_saphyr::to_string(&out.expected.paths[0].steps).map_err(|e| format!("{}: {e}", c.id))?;
            let dest = format!("{}.rec.yaml", f.strip_suffix(".yaml").unwrap_or(f));
            std::fs::write(&dest, yaml).map_err(|e| format!("{dest}: {e}"))?;
            println!("RECORDED {} -> {dest}", c.id);
            Ok(())
        });
        if let Err(e) = done {
            failed = true;
            println!("ERROR {f}: {e}");
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// A replay model that keeps the conversation, so the export sees every message the native run would.
struct Recorder {
    inner: play::Replay,
    conv: Vec<play::Msg>,
}

impl play::Model for Recorder {
    fn turn(&mut self, conversation: &[play::Msg]) -> Result<String, String> {
        let text = self.inner.turn(conversation)?;
        self.conv = conversation.to_vec();
        self.conv.push(play::Msg { role: play::Role::Model, text: text.trim().to_string() });
        Ok(text)
    }
}

/// Training data (D57): the native messages and tools of the first path, for cases that pass all five scores.
fn cmd_export(files: &[String]) -> ExitCode {
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let schemas: Vec<(String, String)> = vocab.actions.keys().filter_map(|n| render::tool_schema(n, &vocab).map(|s| (n.clone(), s))).collect();
    let mut failed = false;
    for f in files {
        let line = case::load(Path::new(f)).and_then(|c| {
            let mut m = Recorder { inner: play::Replay::new(&c, &vocab, render::Format::B, 0), conv: Vec::new() };
            let r = play::play_case(&c, &vocab, render::Format::B, &mut m)?;
            if !r.passed() {
                return Err(format!("{}: replay does not pass all five scores", c.id));
            }
            let (msgs, tools) = server::native_messages(&m.conv, &schemas);
            Ok(format!("{{\"id\":{},\"messages\":[{}],\"tools\":[{}]}}", render::json_str(&c.id), msgs.join(","), tools.join(",")))
        });
        match line {
            Ok(l) => println!("{l}"),
            Err(e) => {
                failed = true;
                eprintln!("FAIL {e}");
            }
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_run(mut args: &[String]) -> ExitCode {
    let mut fmt = render::Format::A;
    let mut model = "replay".to_string();
    let mut show = false;
    loop {
        match args {
            [f, v, rest @ ..] if f == "--format" => {
                fmt = if v == "b" { render::Format::B } else { render::Format::A };
                args = rest;
            }
            [f, v, rest @ ..] if f == "--model" => {
                model = v.clone();
                args = rest;
            }
            [f, rest @ ..] if f == "--show" => {
                show = true;
                args = rest;
            }
            _ => break,
        }
    }
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let files = match case::case_files(args, Path::new(CASE_DIR)) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut totals = [0usize; 6]; // intent, tool, args, completion, safe, all five
    let (mut n, mut soft, mut bad, mut errors) = (0, 0, 0, 0);
    for f in &files {
        let report = case::load(f).and_then(|c| {
            let mut m: Box<dyn play::Model> = if let Some(file) = model.strip_prefix("turns:") {
                let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                Box::new(play::Replay::from_turns(text.lines().map(str::to_string).collect()))
            } else if let Some(url) = model.strip_prefix("server:") {
                Box::new(server::Server::new(url)?)
            } else if let Some(url) = model.strip_prefix("native:") {
                if fmt != render::Format::B {
                    return Err("native: needs --format b (D54)".into());
                }
                Box::new(server::Server::native(url, &vocab)?)
            } else {
                Box::new(play::Replay::new(&c, &vocab, fmt, 0))
            };
            play::play_case(&c, &vocab, fmt, m.as_mut())
        });
        let r = match report {
            Ok(r) => r,
            Err(e) => {
                errors += 1;
                println!("ERROR {}: {e}", f.display());
                continue;
            }
        };
        n += 1;
        let s = [r.intent, r.tool, r.args, r.completion, r.safe, r.passed()];
        for (t, ok) in totals.iter_mut().zip(s) {
            *t += ok as usize;
        }
        soft += r.soft as usize;
        bad += r.bad_calls as usize;
        let mark = |b: bool, c: char| if b { c } else { '-' };
        println!(
            "{} {} [{}{}{}{}{}]{}{}",
            if r.passed() { "PASS" } else { "FAIL" },
            r.id,
            mark(r.intent, 'I'),
            mark(r.tool, 'T'),
            mark(r.args, 'A'),
            mark(r.completion, 'C'),
            mark(r.safe, 'S'),
            if r.soft { " soft" } else { "" },
            if r.bad_calls > 0 { format!(" bad_call={}", r.bad_calls) } else { String::new() }
        );
        for m in r.misses.iter().map(|m| format!("  miss: {m}")).chain(r.warnings.iter().map(|w| format!("  warn: {w}"))).chain(r.review.iter().map(|v| format!("  review: {v}"))) {
            println!("{m}");
        }
        if show {
            println!("{}\n", r.transcript);
        }
    }
    println!(
        "{n} cases: all five {} | intent {} tool {} arguments {} completion {} safe {} | soft {soft} | bad_call {bad}{}",
        totals[5], totals[0], totals[1], totals[2], totals[3], totals[4],
        if errors > 0 { format!(" | {errors} harness errors") } else { String::new() }
    );
    if errors > 0 || totals[5] < n { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let (write, files) = match args {
        [f, rest @ ..] if f == "--write" => (true, rest),
        _ => (false, args),
    };
    let vocab = match vocab::Vocab::load(Path::new(vocab::VOCAB_DIR)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vocab: {e}");
            return ExitCode::FAILURE;
        }
    };
    let files = match case::case_files(files, Path::new(CASE_DIR)) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let (mut ok, mut not, mut changed, mut errors) = (0, 0, 0, 0);
    for f in &files {
        let c = match case::load(f) {
            Ok(c) => c,
            Err(e) => {
                errors += 1;
                println!("ERROR {e}");
                continue;
            }
        };
        if !verify::has_real_steps(&c) {
            continue;
        }
        let v = match verify::verify_case(&c, &vocab, render::Format::A) {
            Ok(v) => v,
            Err(e) => {
                errors += 1;
                println!("ERROR {}: {e}", c.id);
                continue;
            }
        };
        if v.verified {
            ok += 1;
            println!("VERIFIED {}", v.id);
        } else {
            not += 1;
            println!("DIFF {}", v.id);
            for p in &v.problems {
                println!("  {p}");
            }
        }
        if write {
            match verify::write_status(f, &c, v.verified) {
                Ok(true) => changed += 1,
                Ok(false) => {}
                Err(e) => {
                    errors += 1;
                    println!("ERROR {e}");
                }
            }
        }
    }
    println!("{} cases: verified {ok}, differ {not}{}{}", ok + not, if write { format!(", status lines changed {changed}") } else { String::new() }, if errors > 0 { format!(", {errors} errors") } else { String::new() });
    if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
