mod client;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hud;
#[cfg(windows)]
mod icon;
mod parser;
mod protocol;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod theme;

use clap::{Parser, Subcommand};
use client::EventClient;
use parser::{LineSplitter, ParserState};
use protocol::{default_addr, new_session_id, now_ms, WireEvent};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "descend", version, about = "Lightweight Windows training loss HUD and CLI log forwarder")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Wrap a training command, forward stdout/stderr verbatim, and stream loss metrics to the HUD
    Run {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long)]
        no_spawn: bool,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        cmd: Vec<String>,
    },
    /// Read stdin, tee verbatim to stdout, and stream loss metrics to the HUD
    Pipe {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long)]
        no_spawn: bool,
    },
    /// Tail a log file and stream loss metrics to the HUD
    Watch {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long)]
        tail: bool,
        #[arg(long)]
        no_spawn: bool,
    },
    /// Launch the background system tray + floating HUD window
    Hud {
        #[arg(long)]
        hidden: bool,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long, hide = true)]
        allow_hidden_desktop: bool,
        #[arg(long, hide = true)]
        no_desktop_hop: bool,
    },
    /// Emit synthetic training logs (CPU-only) to test or demo the HUD
    Demo {
        #[arg(long, default_value = "demo-sft-run")]
        name: String,
        #[arg(long, default_value_t = 80)]
        steps: u64,
        #[arg(long, default_value_t = 160)]
        interval_ms: u64,
        #[arg(long)]
        fast: bool,
        #[arg(long)]
        nan: bool,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long)]
        no_spawn: bool,
    },
    /// Render offscreen HiDPI PNG previews for visual verification
    #[command(hide = true)]
    RenderPreview {
        #[arg(long)]
        out: PathBuf,
    },
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.command {
        None => {
            #[cfg(windows)]
            {
                hud::detach_if_standalone_console();
                if let Err(e) = hud::run_hud(default_addr(), false, false, false) {
                    eprintln!("descend hud error: {e}");
                    1
                } else {
                    0
                }
            }
            #[cfg(not(windows))]
            {
                non_windows_hud_notice()
            }
        }
        Some(Commands::Hud {
            hidden,
            addr,
            allow_hidden_desktop,
            no_desktop_hop,
        }) => {
            #[cfg(windows)]
            {
                hud::detach_if_standalone_console();
                if let Err(e) = hud::run_hud(
                    addr.unwrap_or_else(default_addr),
                    hidden,
                    allow_hidden_desktop,
                    no_desktop_hop,
                ) {
                    eprintln!("descend hud error: {e}");
                    1
                } else {
                    0
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (hidden, addr, allow_hidden_desktop, no_desktop_hop);
                non_windows_hud_notice()
            }
        }
        Some(Commands::Run {
            name,
            addr,
            no_spawn,
            cmd,
        }) => cmd_run(name, addr.unwrap_or_else(default_addr), !no_spawn, cmd),
        Some(Commands::Pipe {
            name,
            addr,
            no_spawn,
        }) => cmd_pipe(name, addr.unwrap_or_else(default_addr), !no_spawn),
        Some(Commands::Watch {
            file,
            name,
            addr,
            tail,
            no_spawn,
        }) => cmd_watch(file, name, addr.unwrap_or_else(default_addr), tail, !no_spawn),
        Some(Commands::Demo {
            name,
            steps,
            interval_ms,
            fast,
            nan,
            addr,
            no_spawn,
        }) => cmd_demo(
            name,
            steps,
            if fast { 10 } else { interval_ms },
            nan,
            addr.unwrap_or_else(default_addr),
            !no_spawn,
        ),
        Some(Commands::RenderPreview { out }) => {
            #[cfg(windows)]
            {
                if let Err(e) = renderer::render_preview_suite(&out) {
                    eprintln!("render-preview error: {e}");
                    1
                } else {
                    0
                }
            }
            #[cfg(not(windows))]
            {
                let _ = out;
                non_windows_hud_notice()
            }
        }
    };
    if code != 0 {
        std::process::exit(code);
    }
}

#[cfg(not(windows))]
fn non_windows_hud_notice() -> i32 {
    eprintln!(
        "descend HUD is Windows-only. On Linux/macOS, forward training logs with `descend run|pipe|watch|demo` over SSH (`ssh -R 47891:127.0.0.1:47891`) to a Windows desktop running `descend`."
    );
    1
}

fn infer_run_name(explicit: Option<String>, fallback_cmd: Option<&[String]>) -> String {
    if let Some(n) = explicit.filter(|s| !s.trim().is_empty()) {
        return n;
    }
    if let Some(args) = fallback_cmd {
        for arg in args {
            if arg.ends_with(".py") || arg.ends_with(".ps1") || arg.ends_with(".sh") {
                if let Some(stem) = std::path::Path::new(arg).file_stem().and_then(|s| s.to_str()) {
                    return stem.to_string();
                }
            }
        }
    }
    std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "training".to_string())
}

fn cmd_run(explicit_name: Option<String>, addr: String, spawn: bool, cmd: Vec<String>) -> i32 {
    let run_name = infer_run_name(explicit_name, Some(&cmd));
    let session_id = new_session_id();
    let cwd = std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned());
    let cmd_str = cmd.join(" ");

    let client = Arc::new(EventClient::connect(addr, spawn));
    client.send(WireEvent::Start {
        id: session_id.clone(),
        name: run_name,
        cwd,
        cmd: Some(cmd_str),
        ts_ms: now_ms(),
    });

    let mut command = Command::new(&cmd[0]);
    if cmd.len() > 1 {
        command.args(&cmd[1..]);
    }
    command
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("descend: failed to spawn `{}`: {e}", cmd[0]);
            client.send(WireEvent::Finish {
                id: session_id,
                exit_code: Some(127),
                ts_ms: now_ms(),
            });
            return 127;
        }
    };

    let parser = Arc::new(Mutex::new(ParserState::new()));
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let h_out = stdout_pipe.map(|pipe| {
        let p = Arc::clone(&parser);
        let c = Arc::clone(&client);
        let sid = session_id.clone();
        thread::spawn(move || forward_stream(pipe, io::stdout(), p, c, sid))
    });

    let h_err = stderr_pipe.map(|pipe| {
        let p = Arc::clone(&parser);
        let c = Arc::clone(&client);
        let sid = session_id.clone();
        thread::spawn(move || forward_stream(pipe, io::stderr(), p, c, sid))
    });

    let status = child.wait();
    if let Some(h) = h_out {
        let _ = h.join();
    }
    if let Some(h) = h_err {
        let _ = h.join();
    }

    let exit_code = status.ok().and_then(|s| s.code()).unwrap_or(1);
    client.send(WireEvent::Finish {
        id: session_id,
        exit_code: Some(exit_code),
        ts_ms: now_ms(),
    });
    drop(client);
    exit_code
}

fn forward_stream<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    parser: Arc<Mutex<ParserState>>,
    client: Arc<EventClient>,
    session_id: String,
) {
    let mut splitter = LineSplitter::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = reader.read(&mut buf) {
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        let _ = writer.write_all(chunk);
        let _ = writer.flush();
        let lines = splitter.push(chunk);
        if !lines.is_empty() {
            let mut g = parser.lock().unwrap();
            for line in lines {
                for ev in g.parse_line(&session_id, &line) {
                    client.send(ev);
                }
            }
        }
    }
    if let Some(tail) = splitter.finish() {
        let mut g = parser.lock().unwrap();
        for ev in g.parse_line(&session_id, &tail) {
            client.send(ev);
        }
    }
}

fn cmd_pipe(explicit_name: Option<String>, addr: String, spawn: bool) -> i32 {
    let run_name = infer_run_name(explicit_name, None);
    let session_id = new_session_id();
    let cwd = std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned());

    let client = Arc::new(EventClient::connect(addr, spawn));
    client.send(WireEvent::Start {
        id: session_id.clone(),
        name: run_name,
        cwd,
        cmd: Some("pipe".to_string()),
        ts_ms: now_ms(),
    });

    let parser = Arc::new(Mutex::new(ParserState::new()));
    forward_stream(io::stdin(), io::stdout(), parser, Arc::clone(&client), session_id.clone());

    client.send(WireEvent::Finish {
        id: session_id,
        exit_code: Some(0),
        ts_ms: now_ms(),
    });
    0
}

fn cmd_watch(
    file_path: PathBuf,
    explicit_name: Option<String>,
    addr: String,
    tail_only: bool,
    spawn: bool,
) -> i32 {
    let run_name = explicit_name.unwrap_or_else(|| {
        file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("watch")
            .to_string()
    });
    let session_id = new_session_id();
    let client = EventClient::connect(addr, spawn);
    client.send(WireEvent::Start {
        id: session_id.clone(),
        name: run_name,
        cwd: None,
        cmd: Some(file_path.to_string_lossy().into_owned()),
        ts_ms: now_ms(),
    });

    let file = match File::open(&file_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("descend watch: cannot open {}: {e}", file_path.display());
            return 1;
        }
    };

    let mut reader = BufReader::new(file);
    if tail_only {
        let _ = reader.seek(SeekFrom::End(0));
    }

    let mut splitter = LineSplitter::new();
    let mut parser = ParserState::new();
    let mut buf = [0u8; 4096];

    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                thread::sleep(Duration::from_millis(120));
                if let Ok(meta) = std::fs::metadata(&file_path) {
                    if let Ok(pos) = reader.stream_position() {
                        if meta.len() < pos {
                            let _ = reader.seek(SeekFrom::Start(0));
                        }
                    }
                }
            }
            Ok(n) => {
                for line in splitter.push(&buf[..n]) {
                    for ev in parser.parse_line(&session_id, &line) {
                        client.send(ev);
                    }
                }
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn cmd_demo(
    name: String,
    steps: u64,
    interval_ms: u64,
    with_nan: bool,
    addr: String,
    spawn: bool,
) -> i32 {
    let session_id = new_session_id();
    let client = EventClient::connect(addr, spawn);
    client.send(WireEvent::Start {
        id: session_id.clone(),
        name,
        cwd: None,
        cmd: Some("descend demo".to_string()),
        ts_ms: now_ms(),
    });

    let mut parser = ParserState::new();
    let mut stdout = io::stdout();

    for i in 1..=steps {
        let t = i as f64 / steps.max(1) as f64;
        let spike = if i <= 3 { 4.8 * (-(i as f64) * 0.9).exp() } else { 0.0 };
        let jitter = ((i as f64 * 1.73).sin() * 0.09) + ((i as f64 * 4.11).cos() * 0.045);
        let loss = (0.88 + 1.55 * (-3.1 * t).exp() + spike + jitter).max(0.12);
        let lr = 1e-4 * (0.5 * (1.0 + (std::f64::consts::PI * t).cos()));
        let grad_norm = 0.72 + (i as f64 * 0.7).sin().abs() * 0.35;

        let line = if with_nan && i == (steps * 3 / 4).max(4) {
            format!("step={i}/{steps} loss=nan lr={lr:.2e} grad_norm=nan")
        } else {
            format!(
                "{{'loss': {loss:.4}, 'grad_norm': {grad_norm:.3}, 'learning_rate': {lr:.2e}, 'epoch': {:.2}}}",
                t * 3.0
            )
        };
        let prog = format!(" {:>3}%|██████    | {i}/{steps} [00:12<00:24, 1.0it/s]", (i * 100) / steps.max(1));

        let _ = writeln!(stdout, "{prog}");
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();

        for ev in parser.parse_line(&session_id, &prog) {
            client.send(ev);
        }
        for ev in parser.parse_line(&session_id, &line) {
            client.send(ev);
        }

        if i % 15 == 0 {
            let eval_loss = loss + 0.08 + if i > steps * 7 / 10 { 0.14 } else { 0.0 };
            let ev_line = format!("{{'eval_loss': {eval_loss:.4}, 'epoch': {:.2}}}", t * 3.0);
            let _ = writeln!(stdout, "{ev_line}");
            let _ = stdout.flush();
            for ev in parser.parse_line(&session_id, &ev_line) {
                client.send(ev);
            }
        }

        if with_nan && i == (steps * 3 / 4).max(4) {
            break;
        }
        if interval_ms > 0 {
            thread::sleep(Duration::from_millis(interval_ms));
        }
    }

    client.send(WireEvent::Finish {
        id: session_id,
        exit_code: Some(if with_nan { 1 } else { 0 }),
        ts_ms: now_ms(),
    });
    0
}
