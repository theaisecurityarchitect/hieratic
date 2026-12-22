//! The command line program: `render`, `check`, `expand`, `inspect`,
//! `accessibility`, `schema` and `example`.

use std::io::{Read, Write};
use std::process::ExitCode;

use hieratic::{Limits, Options, Problem};

const USAGE: &str = "\
Hieratic writes Word documents from JSON.

Usage:
  hieratic render <input.json> -o <output.docx>   write a DOCX file
  hieratic check  <input.json>                    list what is wrong, write nothing
  hieratic expand <input.json>                    print the document with its data filled in
  hieratic inspect <file.docx>                    print what a Word file holds that changes can name
  hieratic accessibility <file.docx>              print what keeps people from reading a Word file
                                                  who do not see well
  hieratic schema [part]                          print the JSON Schema of the format, or the
                                                  short one of a part, such as table or page
  hieratic example [part]                         print a small document that shows a part;
                                                  without a name, list all parts

check and render also warn about what has no effect, such as a number asked
for a heading in a document whose headings are not numbered.

Use \"-\" as the input to read from standard input, and as the output to
write to standard output. After \"--\" every argument is a file name, also
one that starts with \"-\".

A document may name pictures, a Word file to use as its template, or a
Word file to change. Hieratic opens only the files handed over with
--file, and never uses the network.

Options:
  -o, --output <file>   where the document is written, or a schema or example
  --file [name=]<file>  hand over a file the document may name: under its
                        file name, or under the name in front of the first
                        \"=\"; may be given many times, and a later file takes
                        the place of an earlier one of the same name
  --data <data.json>    values for the placeholders of the document, laid over
                        its own \"data\"
  --csv <name>=<file>   a table for the data, as a list under this name; its
                        first line names the columns; may be given many times
  --decimal <. or ,>    the sign before the decimal places of numbers in these
                        tables; without it, numbers that could be read in two
                        ways stay texts
  --password-file <f>   a text file with a password on its only line: render
                        encrypts the document with it, and a template, a file
                        to change or one to inspect that is encrypted is
                        opened with it
  --json                report problems and warnings as JSON, for programs; on standard
                        error if the document itself goes to standard output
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
    files: Vec<String>,
    data: Option<String>,
    tables: Vec<String>,
    decimal: Option<char>,
    password: Option<String>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        command: String::new(),
        input: None,
        output: None,
        json: false,
        files: Vec::new(),
        data: None,
        tables: Vec::new(),
        decimal: None,
        password: None,
    };
    let mut it = args.iter();
    let mut only_names = false;
    while let Some(arg) = it.next() {
        if only_names {
            set_positional(&mut out, arg)?;
            continue;
        }
        match arg.as_str() {
            "--" => only_names = true,
            "-o" | "--output" => {
                out.output = Some(
                    it.next()
                        .ok_or_else(|| format!("{arg} needs a file name"))?
                        .clone(),
                );
            }
            "--file" => out.files.push(
                it.next()
                    .ok_or_else(|| format!("{arg} needs a file name"))?
                    .clone(),
            ),
            flag if flag.starts_with("--file=") => {
                let spec = &flag["--file=".len()..];
                if spec.is_empty() {
                    return Err("--file needs a file name".into());
                }
                out.files.push(spec.to_owned());
            }
            flag if flag.starts_with("--output=") => {
                let name = &flag["--output=".len()..];
                if name.is_empty() {
                    return Err("--output needs a file name".into());
                }
                out.output = Some(name.to_owned());
            }
            "--data" => {
                out.data = Some(
                    it.next()
                        .ok_or_else(|| format!("{arg} needs a file name"))?
                        .clone(),
                );
            }
            flag if flag.starts_with("--data=") => {
                let name = &flag["--data=".len()..];
                if name.is_empty() {
                    return Err("--data needs a file name".into());
                }
                out.data = Some(name.to_owned());
            }
            "--password-file" => {
                out.password = Some(
                    it.next()
                        .ok_or_else(|| format!("{arg} needs a file name"))?
                        .clone(),
                );
            }
            flag if flag.starts_with("--password-file=") => {
                let name = &flag["--password-file=".len()..];
                if name.is_empty() {
                    return Err("--password-file needs a file name".into());
                }
                out.password = Some(name.to_owned());
            }
            "--csv" => out.tables.push(
                it.next()
                    .ok_or_else(|| format!("{arg} needs a name and a file, as name=file.csv"))?
                    .clone(),
            ),
            flag if flag.starts_with("--csv=") => {
                out.tables.push(flag["--csv=".len()..].to_owned());
            }
            "--decimal" => {
                out.decimal = match it.next().map(String::as_str) {
                    Some(".") => Some('.'),
                    Some(",") => Some(','),
                    _ => return Err("--decimal needs \".\" or \",\"".into()),
                };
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

/// Reads a password from a file, where other users of the computer do not see
/// it as they would see an argument. A line end after it does not count, nor
/// does the mark some editors put at the beginning of a file.
fn read_password(path: &str) -> Result<String, String> {
    if path == "-" {
        return Err("--password-file cannot read standard input".into());
    }
    let bytes = read_input(path, 4096)?;
    if bytes.len() > 4096 {
        return Err(format!("{path} holds more than a password"));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{path} is not text in UTF-8"))?;
    let text = text.strip_suffix('\n').unwrap_or(&text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains(char::is_control) {
        return Err(format!(
            "{path} has to hold the password alone, on one line and without control characters"
        ));
    }
    if !(1..=office_lock::MAX_PASSWORD).contains(&text.encode_utf16().count()) {
        return Err(format!(
            "the password in {path} has to have 1 to {} characters",
            office_lock::MAX_PASSWORD
        ));
    }
    Ok(text.to_owned())
}

/// Opens a file that is encrypted; any other stays as it is.
fn opened(data: Vec<u8>, path: &str, password: Option<&str>) -> Result<Vec<u8>, String> {
    match password {
        Some(password) if office_lock::is_locked(&data) => {
            office_lock::unlock(&data, password).map_err(|e| format!("cannot open {path}: {e}"))
        }
        Some(_) if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) => Err(format!(
            "cannot open {path}: it is an old Office file (such as .doc), or an encrypted one that is damaged or cut off"
        )),
        _ => Ok(data),
    }
}

/// Reads the data handed over: a JSON file, and tables that are added to
/// it as lists.
fn load_data(args: &Args, limits: &Limits) -> Result<Option<serde_json::Value>, String> {
    let mut data = match &args.data {
        None => None,
        Some(path) => {
            let bytes = read_input(path, limits.max_input_bytes)?;
            Some(hieratic::read_json(&bytes, limits).map_err(|e| format!("--data {path}: {e}"))?)
        }
    };
    if args.tables.is_empty() {
        return Ok(data);
    }
    let map = data
        .get_or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .ok_or("the data is not an object, so no table can be added to it")?;
    let options = hieratic::csv::CsvOptions {
        decimal: args.decimal,
        delimiter: None,
        texts: Vec::new(),
    };
    for table in &args.tables {
        let (name, path) = table
            .split_once('=')
            .filter(|(name, path)| !name.is_empty() && !path.is_empty())
            .ok_or_else(|| format!("--csv {table} should be written as name=file.csv"))?;
        if !hieratic::data::is_a_name(name) {
            return Err(format!(
                "--csv {table}: \"{name}\" cannot name a value; a name is made of letters, digits and _"
            ));
        }
        let bytes = read_input(path, limits.max_input_bytes)?;
        if bytes.len() > limits.max_input_bytes {
            return Err(format!(
                "--csv {path}: the table has more than {} bytes",
                limits.max_input_bytes
            ));
        }
        let rows = hieratic::csv::read(&bytes, options.clone())
            .map_err(|e| format!("--csv {path}: {e}"))?;
        map.insert(name.to_owned(), rows);
    }
    Ok(data)
}

/// The most bytes all files handed over have together.
const MAX_FILES_BYTES: usize = 512 * 1024 * 1024;

/// Reads the files a document may name. `logo=path/to/file.png` hands the
/// file over under the name `logo`: the first `=` parts name and path.
/// Without `=`, or if the whole text is the path of a file, it goes under
/// its file name. A later file under the same name takes the place of the
/// earlier one. A file larger than a picture may be is refused unread, and
/// a path named twice is read once.
fn load_files(
    specs: &[String],
    limits: &Limits,
    password: Option<&str>,
) -> Result<hieratic::Files, String> {
    let mut files = hieratic::Files::new();
    let mut read: std::collections::BTreeMap<&str, std::sync::Arc<[u8]>> =
        std::collections::BTreeMap::new();
    let mut total = 0usize;
    for spec in specs {
        let whole = || {
            std::path::Path::new(spec)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|name| (name.to_owned(), spec.as_str()))
                .ok_or_else(|| format!("--file {spec}: this is not the name of a file"))
        };
        let (name, path) = match spec.split_once('=') {
            Some((name, path))
                if !name.is_empty()
                    && !name.contains(['/', '\\'])
                    && !std::path::Path::new(spec).is_file() =>
            {
                if path.is_empty() {
                    return Err(format!(
                        "--file {spec}: no path follows the \"=\"; write name=path"
                    ));
                }
                (name.to_owned(), path)
            }
            Some((name, _))
                if name.contains(['/', '\\']) && !std::path::Path::new(spec).exists() =>
            {
                return Err(format!(
                    "--file {spec}: there is no such file; and if \"{name}\" is meant as a name, a name has no \"/\" in it"
                ));
            }
            _ => whole()?,
        };
        if path == "-" {
            return Err("--file cannot read standard input".into());
        }
        let data = match read.get(path) {
            Some(data) => data.clone(),
            None => {
                let data = read_input(path, limits.max_picture_bytes)?;
                if data.len() > limits.max_picture_bytes {
                    return Err(format!(
                        "{path} is larger than {} bytes",
                        limits.max_picture_bytes
                    ));
                }
                total = total.saturating_add(data.len());
                if total > MAX_FILES_BYTES {
                    return Err(format!(
                        "the files handed over have more than {MAX_FILES_BYTES} bytes together"
                    ));
                }
                let data: std::sync::Arc<[u8]> = opened(data, path, password)?.into();
                read.insert(path, data.clone());
                data
            }
        };
        if name.len() > hieratic::picture::MAX_FILE_NAME {
            return Err(format!(
                "--file {spec}: the name has more than {} bytes; put a shorter one in front, as name=path",
                hieratic::picture::MAX_FILE_NAME
            ));
        }
        if !files.insert(name.clone(), data) {
            return Err(format!(
                "--file {spec}: more than {} files were handed over",
                hieratic::picture::MAX_FILES
            ));
        }
    }
    Ok(files)
}

/// Writes to standard output. A reader that has gone away is no error:
/// `hieratic schema | head` ends quietly.
fn print(text: &str) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(format!("cannot write standard output: {e}")),
    }
}

/// Writes a line to standard error. Nothing can be done if that fails. What
/// a file or its name says must not steer the terminal or look like another
/// line, so signs that could are shown as what they are.
fn complain(text: &str) {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if hieratic::decode::steers(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    let _ = writeln!(std::io::stderr().lock(), "{shown}");
}

/// JSON in which signs that could steer a terminal are escaped, also those
/// that JSON itself allows.
fn plain_json(value: &serde_json::Value) -> String {
    let text = format!("{value:#}");
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c != '\n' && hieratic::decode::steers(c) {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The problems with the options that help. The library knows of none.
fn with_options(problems: Vec<Problem>) -> Vec<Problem> {
    let one = |mut p: Problem| {
        if let Some(hint) = p.hint.as_mut().filter(|h| h.starts_with("hand ")) {
            if hint.contains(" over under ") {
                hint.push_str(", with --file");
            }
        } else if p.message.contains("encrypted with a password") {
            let hint = p.hint.get_or_insert_default();
            hint.push_str(if hint.is_empty() { "" } else { " " });
            hint.push_str("(--password-file opens it)");
        }
        p
    };
    problems.into_iter().map(one).collect()
}

fn as_json(problems: &[Problem]) -> Vec<serde_json::Value> {
    let one =
        |p: &Problem| serde_json::json!({"path": p.path, "message": p.message, "hint": p.hint});
    problems.iter().map(one).collect()
}

/// Says that the document is good, and what it says without any effect:
/// where `report` would report the problems.
fn approve(warnings: &[Problem], json: bool, to_stderr: bool) -> Result<(), String> {
    if !json {
        for w in warnings {
            complain(&format!("warning: {w}"));
        }
        return Ok(());
    }
    let out = serde_json::json!({"ok": true, "problems": [], "warnings": as_json(warnings)});
    if to_stderr {
        let _ = writeln!(std::io::stderr().lock(), "{}", plain_json(&out));
        Ok(())
    } else {
        print(&format!("{}\n", plain_json(&out)))
    }
}

/// Reports the problems: as JSON on standard output, or on standard error
/// if `to_stderr` says that standard output carries the document; as plain
/// lines on standard error otherwise.
fn report(problems: &[Problem], json: bool, to_stderr: bool) -> Result<(), String> {
    if json {
        let out = serde_json::json!({ "ok": problems.is_empty(), "problems": as_json(problems) });
        if to_stderr {
            let _ = writeln!(std::io::stderr().lock(), "{}", plain_json(&out));
        } else {
            print(&format!("{}\n", plain_json(&out)))?;
        }
    } else {
        for p in problems {
            complain(&p.to_string());
        }
    }
    Ok(())
}

/// Whether two paths name the same existing file.
fn same_file(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Writes a file so that it is there in full or not at all: first under
/// another name beside it, then moved into place.
fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    let target = std::path::Path::new(path);
    let name = target
        .file_name()
        .ok_or_else(|| format!("cannot write {path}: it is not a file name"))?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}.part", std::process::id()));
    let temp = target.with_file_name(temp_name);
    let result = std::fs::File::create(&temp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&temp, target));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("cannot write {path}: {e}"));
    }
    Ok(())
}

/// Writes a text into the file that was asked for, or to standard output.
fn tell(text: &str, output: Option<&str>) -> Result<ExitCode, String> {
    match output {
        None | Some("-") => print(text)?,
        Some(path) => write_file(path, text.as_bytes())?,
    }
    Ok(ExitCode::SUCCESS)
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print(USAGE)?;
        return Ok(ExitCode::SUCCESS);
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        print(&format!("hieratic {}\n", env!("CARGO_PKG_VERSION")))?;
        return Ok(ExitCode::SUCCESS);
    }
    let args = parse_args(args)?;
    let mut options = Options::default();
    let tells = matches!(args.command.as_str(), "schema" | "example");
    if tells && !args.files.is_empty() {
        return Err(format!("{} takes no files", args.command));
    }
    if tells && (args.data.is_some() || !args.tables.is_empty() || args.decimal.is_some()) {
        return Err(format!("{} takes no data", args.command));
    }
    if args.decimal.is_some() && args.tables.is_empty() {
        return Err("--decimal goes with --csv".into());
    }
    if args.password.is_some() && matches!(args.command.as_str(), "schema" | "example" | "expand") {
        return Err(format!("{} takes no password", args.command));
    }
    let password = args.password.as_deref().map(read_password).transpose()?;
    let password = password.as_deref();
    options.files = load_files(&args.files, &options.limits, password)?;
    options.data = load_data(&args, &options.limits)?;
    let limits: &Limits = &options.limits;
    match args.command.as_str() {
        "schema" => {
            let text = match args.input {
                None => format!("{:#}\n", hieratic::schema()),
                Some(part) => {
                    let schema =
                        hieratic::schema_of(&part).ok_or_else(|| hieratic::unknown_part(&part))?;
                    format!("{schema}\n")
                }
            };
            tell(&text, args.output.as_deref())
        }
        "example" => {
            let text = match args.input {
                None => hieratic::parts()
                    .iter()
                    .map(|(name, what)| format!("{name:16} {what}\n"))
                    .collect(),
                Some(part) => {
                    let example =
                        hieratic::example_of(&part).ok_or_else(|| hieratic::unknown_part(&part))?;
                    format!("{example}\n")
                }
            };
            tell(&text, args.output.as_deref())
        }
        "check" => {
            let input = args.input.ok_or("check needs an input file")?;
            let data = read_input(&input, limits.max_input_bytes)?;
            match hieratic::examine(&data, &options) {
                Ok(warnings) => {
                    approve(&warnings, args.json, false)?;
                    if !args.json {
                        complain("ok");
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    report(&with_options(e.problems()), args.json, false)?;
                    Ok(ExitCode::from(1))
                }
            }
        }
        "render" => {
            let input = args.input.ok_or("render needs an input file")?;
            let output = args.output.ok_or("render needs -o <output.docx>")?;
            let to_stdout = output == "-";
            if !to_stdout && input != "-" && same_file(&input, &output) {
                return Err(format!(
                    "{output} is the input; the document would overwrite it"
                ));
            }
            let data = read_input(&input, limits.max_input_bytes)?;
            match hieratic::render_and_warn(&data, &options) {
                Ok((bytes, warnings)) => {
                    let bytes = match password {
                        Some(password) => office_lock::lock(&bytes, password)
                            .map_err(|e| format!("cannot encrypt the document: {e}"))?,
                        None => bytes,
                    };
                    if to_stdout {
                        let mut out = std::io::stdout().lock();
                        out.write_all(&bytes)
                            .and_then(|()| out.flush())
                            .map_err(|e| format!("cannot write standard output: {e}"))?;
                    } else {
                        write_file(&output, &bytes)?;
                    }
                    approve(&warnings, args.json, to_stdout)?;
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    report(&with_options(e.problems()), args.json, to_stdout)?;
                    Ok(ExitCode::from(1))
                }
            }
        }
        "expand" => {
            let input = args.input.ok_or("expand needs an input file")?;
            let data = read_input(&input, limits.max_input_bytes)?;
            match hieratic::expand(&data, options.data.as_ref(), limits) {
                Ok(filled) => {
                    print(&format!("{filled:#}\n"))?;
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    report(&with_options(e.problems()), args.json, false)?;
                    Ok(ExitCode::from(1))
                }
            }
        }
        command @ ("inspect" | "accessibility") => {
            let input = args
                .input
                .ok_or_else(|| format!("{command} needs a Word file"))?;
            if !args.files.is_empty() || options.data.is_some() {
                return Err(format!("{command} takes one Word file and nothing else"));
            }
            let file = read_input(&input, limits.max_input_bytes)?;
            let file = opened(file, &input, password)?;
            let found = match command {
                "inspect" => hieratic::inspect(&file, limits),
                _ => hieratic::accessibility(&file, limits),
            };
            match found {
                Ok(found) => {
                    print(&format!("{}\n", plain_json(&found)))?;
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    report(&with_options(e.problems()), args.json, false)?;
                    Ok(ExitCode::from(1))
                }
            }
        }
        "" => Err(
            "say what to do: render, check, expand, inspect, accessibility, schema or example"
                .into(),
        ),
        other => Err(format!(
            "unknown command {other}; there are render, check, expand, inspect, accessibility, schema and example"
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            complain(&format!("hieratic: {message}"));
            complain("try: hieratic --help");
            ExitCode::from(2)
        }
    }
}
