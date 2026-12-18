//! The command line program: `render`, `check` and `schema`.

use std::io::{Read, Write};
use std::process::ExitCode;

use hieratic::{Limits, Options, Problem};

const USAGE: &str = "\
Hieratic writes Word documents from JSON.

Usage:
  hieratic render <input.json> -o <output.docx>   write a DOCX file
  hieratic check  <input.json>                    list what is wrong, write nothing
  hieratic schema                                 print the JSON Schema of the format

Use \"-\" as the input to read from standard input, and as the output to
write to standard output.

Options:
  -o, --output <file>   where the document is written
  --json                report problems as JSON, for programs
  -h, --help            show this text
  -V, --version         show the version

Exit status: 0 success, 1 the document has problems, 2 wrong usage or a
file could not be read or written.
";

struct Args {
    command: String,
    input: Option<String>,
    output: Option<String>,
    json: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        command: String::new(),
        input: None,
        output: None,
        json: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => {
                out.output = Some(
                    it.next()
                        .ok_or_else(|| format!("{arg} needs a file name"))?
                        .clone(),
                );
            }
            "--json" => out.json = true,
            "-" => set_positional(&mut out, arg)?,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => set_positional(&mut out, arg)?,
        }
    }
    Ok(out)
}

fn set_positional(out: &mut Args, arg: &str) -> Result<(), String> {
    if out.command.is_empty() {
        out.command = arg.to_owned();
    } else if out.input.is_none() {
        out.input = Some(arg.to_owned());
    } else {
        return Err(format!("unexpected argument {arg}"));
    }
    Ok(())
}

/// Reads the input, at most one byte more than the limit, so that a huge
/// file is refused without being loaded.
fn read_input(path: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let cap = limit as u64 + 1;
    if path == "-" {
        std::io::stdin()
            .lock()
            .take(cap)
            .read_to_end(&mut data)
            .map_err(|e| format!("cannot read standard input: {e}"))?;
    } else {
        std::fs::File::open(path)
            .and_then(|f| f.take(cap).read_to_end(&mut data))
            .map_err(|e| format!("cannot read {path}: {e}"))?;
    }
    Ok(data)
}

fn report(problems: &[Problem], json: bool) {
    if json {
        let list: Vec<serde_json::Value> = problems
            .iter()
            .map(|p| {
                serde_json::json!({
                    "path": p.path,
                    "message": p.message,
                    "hint": p.hint,
                })
            })
            .collect();
        let out = serde_json::json!({ "ok": problems.is_empty(), "problems": list });
        println!("{out:#}");
    } else {
        for p in problems {
            eprintln!("{p}");
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("hieratic {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let args = parse_args(args)?;
    let options = Options::default();
    let limits: &Limits = &options.limits;
    match args.command.as_str() {
        "schema" => {
            if args.input.is_some() {
                return Err("schema takes no input".into());
            }
            println!("{:#}", hieratic::schema());
            Ok(ExitCode::SUCCESS)
        }
        "check" => {
            let input = args.input.ok_or("check needs an input file")?;
            let data = read_input(&input, limits.max_input_bytes)?;
            let problems = hieratic::check(&data, limits);
            report(&problems, args.json);
            if problems.is_empty() {
                if !args.json {
                    eprintln!("ok");
                }
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
        "render" => {
            let input = args.input.ok_or("render needs an input file")?;
            let output = args.output.ok_or("render needs -o <output.docx>")?;
            let data = read_input(&input, limits.max_input_bytes)?;
            match hieratic::render(&data, &options) {
                Ok(bytes) => {
                    if output == "-" {
                        std::io::stdout()
                            .lock()
                            .write_all(&bytes)
                            .map_err(|e| format!("cannot write standard output: {e}"))?;
                    } else {
                        std::fs::write(&output, &bytes)
                            .map_err(|e| format!("cannot write {output}: {e}"))?;
                    }
                    if args.json {
                        report(&[], true);
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    report(&e.problems(), args.json);
                    Ok(ExitCode::from(1))
                }
            }
        }
        "" => Err("say what to do: render, check or schema".into()),
        other => Err(format!(
            "unknown command {other}; there are render, check and schema"
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("hieratic: {message}");
            eprintln!("try: hieratic --help");
            ExitCode::from(2)
        }
    }
}
