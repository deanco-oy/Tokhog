use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use tokhog_core::{CommandCodePlan, Env, Filter, GroupBy, Live, Options, Prices, ScanStats, Scanner, Tool, build};

mod console;
mod output;
mod update;

/// Counts the tokens your AI coding tools used, from the logs on this computer.
#[derive(Parser)]
#[command(version = tokhog_update::VERSION)]
struct Cli {
    #[command(subcommand)]
    view: Option<View>,
    #[command(flatten)]
    common: Common,
}

#[derive(Clone, Subcommand)]
enum View {
    /// Usage by day (the default)
    Daily,
    /// Usage by month
    Monthly,
    /// Usage by model
    Models,
    /// Usage by session, the latest last
    Sessions,
    /// Usage by tool
    Tools,
    /// Usage by project folder
    Projects,
    /// Usage by tool, with OpenCode split by whose service answered
    Providers,
    /// How much of your plans is used, and when it runs out at this pace
    Limits {
        /// Also ask your installed Codex and Claude Code, and OpenCode if you
        /// stored a key. This goes online
        #[arg(long)]
        ask: bool,
        /// Also estimate Command Code's limits, for this plan: go, goat, pro,
        /// max-10x, max-20x or team-pro
        #[arg(long, value_name = "PLAN", value_parser = command_code_plan)]
        command_code: Option<CommandCodePlan>,
    },
    /// Optional: OpenCode Go's limits, which only its service knows
    #[command(subcommand)]
    OpencodeKey(KeyAction),
    /// Show where logs are looked for and what was found
    Sources,
    /// Optional: count Cursor, which keeps its numbers online
    #[command(subcommand)]
    Cursor(CursorAction),
    /// Stop counting logs that a tool has deleted. Tokhog keeps what it read from
    /// those; this cannot be undone
    ForgetDeleted {
        /// Do it. Without this, only say what would be forgotten
        #[arg(long)]
        yes: bool,
    },
    /// Look for a newer version on GitHub and install it. This goes online
    Update {
        /// Only say whether there is one
        #[arg(long)]
        check: bool,
    },
    /// What changed in each version
    Changelog,
}

#[derive(Clone, Subcommand)]
enum KeyAction {
    /// Store the key you use for OpenCode Go in this computer's key store
    Store,
    /// Delete the key from this computer
    Forget,
}

#[derive(Clone, Subcommand)]
enum CursorAction {
    /// Count a usage file you exported from Cursor's dashboard
    Import { file: PathBuf },
    /// Store a team's Admin API key in this computer's key store
    Connect,
    /// Fetch the team's usage from Cursor. This goes online
    Sync {
        /// Only this member's usage
        #[arg(long)]
        email: Option<String>,
    },
    /// Forget the key and delete all Cursor usage kept here
    Disconnect,
}

#[derive(Args)]
struct Common {
    /// First day to count, as YYYY-MM-DD
    #[arg(long, global = true, value_name = "DAY")]
    since: Option<Date>,
    /// Last day to count, as YYYY-MM-DD
    #[arg(long, global = true, value_name = "DAY")]
    until: Option<Date>,
    /// Only these tools, separated by commas; `tokhog sources --json` lists the names
    #[arg(long, global = true, value_name = "TOOLS", value_delimiter = ',', value_parser = parse_tool)]
    tool: Vec<Tool>,
    /// Every day, not only the last 30 with usage
    #[arg(long, global = true)]
    all: bool,
    /// Every digit of every number, not 1.2M
    #[arg(long, global = true)]
    exact: bool,
    /// Print JSON instead of a table
    #[arg(long, global = true)]
    json: bool,
    /// Use UTC days instead of the days of this computer's time zone
    #[arg(long, global = true)]
    utc: bool,
    /// Print what was read and how long it took
    #[arg(long, global = true)]
    stats: bool,
    /// Read all logs again and write the cache anew
    #[arg(long, global = true)]
    rebuild: bool,
    /// Neither read nor write the cache, and count only the logs that are there
    #[arg(long, global = true, conflicts_with = "rebuild")]
    no_cache: bool,
    /// Keep the cache in this file
    #[arg(long, global = true, value_name = "FILE")]
    cache: Option<PathBuf>,
}

fn parse_tool(s: &str) -> Result<Tool, String> {
    Tool::ALL
        .into_iter()
        .find(|t| t.key().eq_ignore_ascii_case(s.trim()))
        .ok_or_else(|| {
            let known: Vec<&str> = Tool::ALL.iter().map(|t| t.key()).collect();
            format!("known tools are {}", known.join(", "))
        })
}

fn main() -> ExitCode {
    // Started with a double-click, the window would close before anyone can read it.
    let own_window = console::is_own_window();
    if own_window {
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            print(info);
            console::wait_for_enter();
        }));
    }
    let code = run(own_window);
    if own_window {
        console::wait_for_enter();
    }
    code
}

fn run(own_window: bool) -> ExitCode {
    let started = std::time::Instant::now();
    let cli = Cli::parse();
    let c = cli.common;
    let view = cli.view.unwrap_or(View::Daily);
    let mut env = Env::current();
    env.move_old_data();
    env.load_folders();
    update::clean_up();
    if let View::Changelog = view {
        // A closed pipe is not an error.
        let _ = writeln!(std::io::stdout(), "{}", update::changelog());
        return ExitCode::SUCCESS;
    }
    if let View::Update { check } = view {
        return match update::update(check) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let View::Cursor(action) = view {
        return match cursor(action, &env.data_dir().join("cursor")) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let View::OpencodeKey(action) = view {
        let done = match action {
            KeyAction::Store => rpassword::prompt_password("OpenCode Go API key (not shown while you type): ")
                .map_err(Into::into)
                .and_then(|key| tokhog_ask::store_key(&key))
                .map(|()| "Stored. `tokhog limits --ask` uses it."),
            KeyAction::Forget => tokhog_ask::forget_key().map(|()| "Key deleted from this computer."),
        };
        return match done {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let View::Limits { ask, command_code } = view {
        return limits(&env, ask, command_code, &c);
    }
    if let View::ForgetDeleted { yes } = view {
        return forget_deleted(env, yes, c);
    }
    let zone = zone(&c);
    let kept = (!c.no_cache).then(|| env.data_dir().join("kept.bin"));
    let cache = (!c.no_cache).then(|| c.cache.unwrap_or_else(|| env.cache_dir().join("cache.bin")));
    let tools = if c.tool.is_empty() { Tool::ALL.to_vec() } else { c.tool };
    let bar = console::Bar::show(c.stats);
    let mut scanner = Scanner::new(Options { env: env.clone(), tools: tools.clone(), cache, kept, rebuild: c.rebuild });
    bar.follow(scanner.monitor());
    let mut stats = scanner.refresh();
    if let Err(e) = scanner.save() {
        stats.errors.push(format!("could not write the cache: {e}"));
    }

    let by = match view {
        View::Daily => GroupBy::Day,
        View::Monthly => GroupBy::Month,
        View::Models => GroupBy::Model,
        View::Sessions => GroupBy::Session,
        View::Projects => GroupBy::Project,
        View::Providers => GroupBy::Provider,
        _ => GroupBy::Tool,
    };
    let filter = Filter { since: c.since, until: c.until, zone };
    let prices = Prices::bundled();
    let report = build(&scanner, &prices, by, &filter);
    let by_tool = own_window.then(|| build(&scanner, &prices, GroupBy::Tool, &filter));
    bar.clear();
    // The process is about to end; handing back every entry is wasted time.
    std::mem::forget(scanner);

    // Whoever names days wants to see just those.
    let few = by == GroupBy::Day && !c.all && c.since.is_none() && c.until.is_none();
    let style = output::Style { zone: filter.zone.clone(), width: width(), exact: c.exact, last: few.then_some(30) };
    let mut text = match (view, c.json) {
        (View::Sources, false) => output::sources(&env, &tools, &report),
        (View::Sources, true) => output::sources_json(&env, &tools, &report),
        (_, true) => output::json(by, &report),
        (_, false) => output::table(by, &report, &style),
    };
    if let Some(tools) = by_tool.filter(|t| !t.rows.is_empty()) {
        text += "\n";
        text += &output::table(GroupBy::Tool, &tools, &style);
        text += "\nFor more views, run `.\\tokhog.exe --help` in a terminal in this folder.\n";
    }
    // A closed pipe, as in `tokhog | head`, is not an error.
    let _ = std::io::stdout().write_all(text.as_bytes());
    warn(&stats, c.stats, started.elapsed());
    ExitCode::SUCCESS
}

fn forget_deleted(env: Env, yes: bool, c: Common) -> ExitCode {
    // What cannot be undone must not leave out a part of what was asked.
    if c.since.is_some() || c.until.is_some() || c.no_cache || c.json {
        eprintln!("error: `forget-deleted` forgets whole logs; of the other options it knows only `--tool` and `--cache`");
        return ExitCode::FAILURE;
    }
    let started = std::time::Instant::now();
    let folder = env.data_dir();
    let mut scanner = Scanner::new(Options {
        tools: if c.tool.is_empty() { Tool::ALL.to_vec() } else { c.tool },
        cache: Some(c.cache.unwrap_or_else(|| env.cache_dir().join("cache.bin"))),
        kept: Some(env.data_dir().join("kept.bin")),
        rebuild: c.rebuild,
        env,
    });
    let stats = scanner.refresh();
    warn(&stats, c.stats, started.elapsed());
    let deleted = scanner.deleted();
    let logs = if deleted.logs == 1 { "log" } else { "logs" };
    let what = format!("{} deleted {logs} with {} tokens", deleted.logs, deleted.tokens);
    let done = if yes { scanner.forget_deleted() } else { scanner.save() };
    if let Err(e) = done {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    if yes {
        println!("Forgot {what}. A Tokhog window that is open shows this after its next start.");
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
        for copy in files.filter(|f| f.extension().is_some_and(|e| e == "damaged")) {
            println!("A damaged file with such use is still in {}. Delete it if you do not need it.", copy.display());
        }
    } else {
        println!("{what} in the totals. To forget them for good, run `tokhog forget-deleted --yes`.");
    }
    ExitCode::SUCCESS
}

fn zone(c: &Common) -> TimeZone {
    if c.utc { TimeZone::UTC } else { TimeZone::system() }
}

fn command_code_plan(key: &str) -> Result<CommandCodePlan, &'static str> {
    CommandCodePlan::ALL.into_iter().find(|p| p.key() == key).ok_or("not one of the plans")
}

fn limits(env: &Env, ask: bool, command_code: Option<CommandCodePlan>, c: &Common) -> ExitCode {
    // Only what is newest matters, so the cache of the other views is no help.
    let mut tools = vec![Tool::Codex];
    if command_code.is_some() {
        // OpenCode can work with Command Code's models too.
        tools.extend([Tool::CommandCode, Tool::OpenCode]);
    }
    let mut live = Live::open_in(env.clone(), env.data_dir(), tools);
    live.set_command_code_plan(command_code);
    live.refresh();
    let mut code = ExitCode::SUCCESS;
    if ask {
        let answers = std::thread::scope(|s| {
            [
                ("Claude Code", s.spawn(|| tokhog_ask::claude(env))),
                ("Codex", s.spawn(|| tokhog_ask::codex(env))),
                ("OpenCode Go", s.spawn(tokhog_ask::opencode_go)),
            ]
            .map(|(name, run)| (name, run.join().expect("no panic")))
        });
        for (name, answer) in answers {
            match answer {
                Ok(list) => {
                    if let Err(e) = live.tell(&list) {
                        eprintln!("warning: could not keep the answer: {e}");
                    }
                }
                Err(e) => eprintln!("{name}: {e}"),
            }
        }
    }
    if let Err(e) = live.save() {
        eprintln!("warning: could not write the cache: {e}");
        code = ExitCode::FAILURE;
    }
    let list = live.limits();
    let text = if c.json { output::limits_json(&list) } else { output::limits(&list, &zone(c)) };
    let _ = std::io::stdout().write_all(text.as_bytes());
    code
}

fn cursor(action: CursorAction, folder: &Path) -> Result<String, tokhog_cursor::Error> {
    use tokhog_cursor as cursor;
    Ok(match action {
        CursorAction::Import { file } => {
            cursor::import(&file, folder)?;
            "Imported. Cursor now shows up in every report.".to_owned()
        }
        CursorAction::Connect => {
            let key = rpassword::prompt_password("Cursor Admin API key (not shown while you type): ")?;
            cursor::store_key(&key)?;
            "Stored. `tokhog cursor sync` fetches the usage.".to_owned()
        }
        CursorAction::Sync { email } => {
            let n = cursor::sync(cursor::API, &cursor::key()?, email.as_deref(), folder)?;
            format!("Fetched {n} requests.")
        }
        CursorAction::Disconnect => {
            cursor::forget_key()?;
            cursor::forget_usage(folder)?;
            "Key and Cursor usage deleted from this computer.".to_owned()
        }
    })
}

/// Room for the table, if a person is looking at it.
fn width() -> Option<usize> {
    if !std::io::stdout().is_terminal() {
        return None;
    }
    let columns = std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok());
    columns.or_else(|| terminal_size::terminal_size().map(|(w, _)| w.0.into()))
}

fn warn(stats: &ScanStats, detailed: bool, took: std::time::Duration) {
    for e in &stats.errors {
        // It can hold the name of a file.
        eprintln!("warning: {}", output::shown(e, 1000));
    }
    if stats.bad_lines > 0 {
        eprintln!("warning: {} lines looked like usage but could not be read", stats.bad_lines);
    }
    if detailed {
        eprintln!(
            "{} files, {} read ({:.1} MB), {} repeated requests left out, {:.1} ms",
            stats.files,
            stats.files_read,
            stats.bytes_read as f64 / 1e6,
            stats.copies,
            took.as_secs_f64() * 1e3,
        );
    }
}
