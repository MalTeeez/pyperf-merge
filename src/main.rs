use anyhow::{Context, Ok, Result};
use clap::{Parser, arg, command};
use regex::RegexBuilder;
use std::{collections::HashMap, fs, io::Write};

#[derive(Parser, Debug, Clone)]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[arg(long)]
    perf_report: std::path::PathBuf,
    #[arg(long)]
    pyspy_record: std::path::PathBuf,
}

#[derive(Clone)]
struct Frame {
    symbol: String,
    file_name: String,
    _lineno: i32,
}

struct PerfFrame {
    symbol: String,
    file_name: String,
    lineno: i32,
    is_py: bool,
}

#[derive(Clone)]
struct Stack {
    _count: i32,
    frames: Vec<Frame>,
}

struct PerfStack {
    count: i32,
    frames: Vec<PerfFrame>,
}

struct PerfReport {
    header: String,
    count: i32,
    stacks: Vec<PerfStack>,
}

struct PyFunctionTraces {
    name: String,
    file_name: String,
    // A Vec of <File Line Number, Frames after Function>
    post_func_traces: Vec<(i32, Stack)>,
}

fn main() {
    let args = Cli::parse();
    let mut perf_content = parse_perf_file(args.perf_report.as_path()).unwrap();
    let pyspy_content = parse_pyspy_file(args.pyspy_record.as_path()).unwrap();

    // Metrics over the whole process
    let mut annotated_frames = 0;
    let mut missed_traces = 0;
    let mut annotated_traces = 0;
    let mut differing_pairs: HashMap<(String, String), i32> = HashMap::new();

    for stack in perf_content.stacks.iter_mut() {
        let stack_len = stack.frames.len();
        let mut stack_annotated = false;
        'stack_frames: for frame_idx in 0..stack_len {
            let frame = &stack.frames[frame_idx];
            let stack_id = frame.symbol.clone() + frame.file_name.as_str();

            if frame.is_py {
                match pyspy_content.get(&stack_id) {
                    Some(py_function) => {
                        if frame.file_name != py_function.file_name {
                            continue 'stack_frames;
                        }

                        'pyfunc_stacks: for (func_line, func_frames) in py_function.post_func_traces.iter() {
                            if stack_len - frame_idx == func_frames.frames.len() {
                                // Check if traces after the function match with the python version
                                for (perf_frame, pyspy_frame) in stack.frames[frame_idx + 1..]
                                    .iter()
                                    .zip(func_frames.frames.iter())
                                {
                                    if perf_frame.symbol != pyspy_frame.symbol
                                        || (!(perf_frame.file_name.starts_with("/build/Python-") && pyspy_frame.file_name.ends_with("python3.13d")) && perf_frame.file_name != pyspy_frame.file_name)
                                    {
                                        //Maybe add debugging here if no worky
                                        // println!(
                                        //     "Discarding variant {func_line} for function {:?} due to differing frames (perf: {}:{}, pyspy: {}:{})",
                                        //     py_function.name,
                                        //     perf_frame.symbol,
                                        //     perf_frame.file_name,
                                        //     pyspy_frame.symbol,
                                        //     pyspy_frame.file_name
                                        // );

                                        *differing_pairs.entry((perf_frame.symbol.clone(), pyspy_frame.symbol.clone())).or_insert(0) += 1;

                                        continue 'pyfunc_stacks;
                                    }
                                }

                                stack.frames[frame_idx].lineno = *func_line;
                                annotated_frames += 1;
                                annotated_traces += stack.count;
                                stack_annotated = true;
                                continue 'stack_frames;
                            } else {
                                // println!(
                                //     "Discarding variant {func_line} for function {:?} due to differing remaining stack sizes (perf: {:?}, pyspy: {:?})",
                                //     py_function.name,
                                //     stack_len - frame_idx,
                                //     func_frames.frames.len()
                                // )
                            }
                        }

                    }
                    None => {
                        //println!("Failed to find python trace of function {:?} in file {:?}", frame.symbol, frame.file_name),
                    }
                }
            }
        }
        if !stack_annotated {
            missed_traces += stack.count;
        }
    }

    let out_path = args
        .perf_report
        .as_path()
        .parent()
        .unwrap()
        .join("pyperf.txt");
    let mut perf_file = std::fs::File::create(out_path.clone()).unwrap();

    perf_file.write_all(perf_content.header.as_bytes()).unwrap();

    for stack in perf_content.stacks.iter() {
        let mut stack_str = stack.count.to_string() + " ";
        let mut frames = Vec::new();
        for frame in stack.frames.iter() {
            let mut frame_str = frame.symbol.to_string() + " " + frame.file_name.as_str();
            if frame.lineno > 0 {
                frame_str += &(":".to_owned() + frame.lineno.to_string().as_str());
            }
            frames.push(frame_str);
        }
        stack_str += &(frames.join(";").to_string() + "\n");
        perf_file.write_all(stack_str.as_bytes()).unwrap()
    }

    // println!("Differing pairs: ");
    // let mut differing_pairs_sorted: Vec<(&(String, String), &i32)> = differing_pairs.iter().collect();
    // differing_pairs_sorted.sort_by(|a, b| a.1.cmp(b.1));
    // let max_perf = differing_pairs_sorted.iter().map(|(k, _)| k.0.len()).max().unwrap_or(0);
    // let max_pyspy = differing_pairs_sorted.iter().map(|(k, _)| k.1.len()).max().unwrap_or(0);
    // for ((perf_sym, pyspy_sym), count) in differing_pairs_sorted {
    //     println!("{count:>6} - (perf) {perf_sym:<max_perf$}  -  {pyspy_sym:<max_pyspy$} (pyspy)")
    // }

    println!(
        "Wrote {:?} traces to {out_path:?} after adding lines to {annotated_frames} frames ({annotated_traces} events). Missed lines for {missed_traces} out of {} events.",
        perf_content.stacks.len(),
        perf_content.count
    )
}


fn parse_pyspy_file(file_path: &std::path::Path) -> Result<HashMap<String, PyFunctionTraces>> {
    let line_pattern = RegexBuilder::new(r"^(?<stack>.+) (?<count>\d+)$")
        .multi_line(true)
        .build()
        .unwrap();

    let trace_pattern =
        RegexBuilder::new(r"^(?<symbol>.+?) \((?<file>.+?)(?::)?(?<lineno>\d+)?\)$")
            .multi_line(true)
            .build()
            .unwrap();

    let file_content =
        bytes_to_utf16_string(&fs::read(file_path).expect("Missing pyspy raw record file"));

    let mut report = HashMap::new();

    for line in file_content.lines() {
        if let Some(line_match) = line_pattern.captures(line) {
            let count: i32 = line_match["count"].parse::<i32>().unwrap_or(0);
            let frames: &str = &line_match["stack"];

            if count < 1 {
                continue;
            };

            // Vec of (symbol:file (id), lineno, stack)
            let mut active_py_stacks: Vec<(String, i32, Stack)> = Vec::new();

            for frame in frames.split(";") {
                if let Some(frame_match) = trace_pattern.captures(frame) {
                    let symbol: String = frame_match["symbol"].to_string();
                    let file: String = frame_match["file"].to_string();
                    let lineno: i32 = frame_match
                        .name("lineno")
                        .map(|m| m.as_str().parse::<i32>().unwrap_or(0))
                        .unwrap_or(0);

                    let frame_obj = Frame {
                        file_name: file.clone(),
                        symbol: symbol.clone(),
                        _lineno: lineno,
                    };

                    for (_, _, function_stack) in active_py_stacks.iter_mut() {
                        function_stack.frames.push(frame_obj.clone());
                    }

                    // Only add the stack to the ones that frames should be added to now,
                    // Because we dont want the function itself appearing in there.
                    if file.ends_with(".py") && lineno > 0 {
                        let stack_id = symbol.clone() + file.clone().as_str();
                        report.entry(stack_id.clone()).or_insert(PyFunctionTraces {
                            name: symbol.clone(),
                            file_name: file.clone(),
                            post_func_traces: Vec::new(),
                        });

                        let stack: Stack = Stack {
                            _count: count,
                            frames: Vec::new(),
                        };
                        active_py_stacks.push((stack_id, lineno, stack));
                    }
                }
            }

            for entry in active_py_stacks.iter() {
                report
                    .get_mut(&entry.0)
                    .unwrap()
                    .post_func_traces
                    .push((entry.1, entry.2.clone()));
            }
        }
    }

    // for pytrace in report.values() {
    //     println!("Found {:?} variants for python method {} in {}", pytrace.post_func_traces.len(), pytrace.name, pytrace.file_name);
    // }
    println!("Parsed pyspy file with {} py signatures", report.len());

    Ok(report)
}

fn parse_perf_file(file_path: &std::path::Path) -> Result<PerfReport> {
    let line_pattern = RegexBuilder::new(r"^(?<count>\d+) (?<stack>.+)$")
        .multi_line(true)
        .build()
        .unwrap();
    let trace_pattern = RegexBuilder::new(
        r"^^(?<prefix>.+::)?(?<symbol>.+?)(?: |:)(?<file>.+)(?<lineno>(?::)\d+)?\s*(?:\(inlined\))?$",
    )
    .multi_line(true)
    .build()
    .unwrap();

    let file_content =
        bytes_to_utf16_string(&fs::read(file_path).expect("Missing perf report file"));

    // Cut out header
    let header = RegexBuilder::new(r"^(#.+?^#\s\.{4,}.*?#)$")
        .dot_matches_new_line(true)
        .multi_line(true)
        .build()
        .unwrap()
        .captures(&file_content);

    let mut report: PerfReport = PerfReport {
        header: header
            .context("Failed to read perf report file")?
            .get(1)
            .context("Perf report file is missing header")?
            .as_str()
            .to_string()
            + "\n",
        count: 0,
        stacks: Vec::new(),
    };

    let mut py_symbols = 0;

    // Go per trace (line), ignore others
    for line in file_content.lines() {
        if let Some(line_match) = line_pattern.captures(line) {
            let count: i32 = line_match["count"].parse::<i32>().unwrap_or(0);
            let frames: &str = &line_match["stack"];

            if count < 1 {
                continue;
            };

            report.count += count;
            let mut stack: PerfStack = PerfStack {
                count,
                frames: Vec::new(),
            };

            for frame in frames.split(";") {
                if let Some(frame_match) = trace_pattern.captures(frame) {
                    let symbol: String = frame_match["symbol"].to_string();
                    let file: String = frame_match["file"].to_string();
                    let lineno: i32 = frame_match
                        .name("lineno")
                        .map(|m| m.as_str().parse::<i32>().unwrap_or(0))
                        .unwrap_or(0);
                    let is_py = frame_match.name("prefix").is_some();

                    if is_py {
                        py_symbols += 1;
                    }

                    stack.frames.push(PerfFrame {
                        symbol,
                        file_name: file,
                        lineno,
                        is_py,
                    });
                }
            }

            if !stack.frames.is_empty() {
                report.stacks.push(stack);
            }
        }
    }

    println!("Parsed perf file with {py_symbols} py symbols");

    Ok(report)
}

fn bytes_to_utf16_string(bytes: &[u8]) -> String {
    let bytes_to_u16: Option<fn([u8; 2]) -> u16> = match bytes[0..2] {
        [0xFF, 0xFE] => Some(u16::from_le_bytes),
        [0xFE, 0xFF] => Some(u16::from_be_bytes),
        _ => None,
    };
    match bytes_to_u16 {
        Some(to_u16) => String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|chunk| to_u16([chunk[0], chunk[1]]))
                .collect::<Vec<u16>>(),
        ),
        None => String::from_utf8(bytes.to_vec()).unwrap(),
    }
}
