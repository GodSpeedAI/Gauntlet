//! `gauntlet label` · `gauntlet judgments` (issue #46): the owner's side of
//! shadow model judgment. `judgments` lists the recorded
//! `model_judgment_observation@v1` records with their labels; `label`
//! writes the owner's ground truth (`label_source = "owner"`) for one
//! observation and refuses a second label. Labels are append-only and the
//! model rung has no path to either command.

use std::process::ExitCode;

use gauntlet_app::verify::shadow::{JudgmentRow, label_owner, list_judgments};
use gauntlet_domain::RunId;
use gauntlet_ports::json::{self, JsonValue};
use gauntlet_ports::model_judgment::Truth;

use crate::compose::open_operator_surface;
use crate::context::resolve_context;

const JUDGMENTS_USAGE: &str = "usage: gauntlet judgments [--run <run-id>] [--unlabelled] [--json]";
const LABEL_USAGE: &str =
    "usage: gauntlet label <observation-id> --truth pass|fail [--note <text>]";

fn bound() -> gauntlet_ports::deadline::Deadline {
    crate::context::doctor_bound()
}

/// `gauntlet judgments [--run <run-id>] [--unlabelled] [--json]`.
pub fn judgments(args: &[String]) -> ExitCode {
    let mut run: Option<String> = None;
    let mut unlabelled = false;
    let mut as_json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--run" => match args.get(index + 1) {
                Some(value) if run.is_none() => {
                    run = Some(value.clone());
                    index += 2;
                }
                _ => {
                    eprintln!("gauntlet judgments: --run requires one run id");
                    return ExitCode::from(2);
                }
            },
            "--unlabelled" => {
                unlabelled = true;
                index += 1;
            }
            "--json" => {
                as_json = true;
                index += 1;
            }
            other => {
                eprintln!("gauntlet judgments: unknown argument '{other}'");
                println!("{JUDGMENTS_USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let run_id = match run.as_deref().map(RunId::new) {
        Some(Ok(run_id)) => Some(run_id),
        Some(Err(_)) => {
            eprintln!("gauntlet judgments: the --run value is not a valid run id (ULID grammar)");
            return ExitCode::FAILURE;
        }
        None => None,
    };
    let context = match resolve_context(None) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("gauntlet judgments: the configuration did not resolve: {error}");
            return ExitCode::FAILURE;
        }
    };
    let surface = match open_operator_surface(&context) {
        Ok(surface) => surface,
        Err(error) => {
            eprintln!("gauntlet judgments: {error}");
            return ExitCode::FAILURE;
        }
    };
    let rows = match list_judgments(surface.state.as_ref(), run_id.as_ref(), unlabelled, bound()) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("gauntlet judgments: {error}");
            return ExitCode::FAILURE;
        }
    };
    for row in &rows {
        if as_json {
            println!("{}", row_json(row));
        } else {
            println!("{}", row_line(row));
        }
    }
    if !as_json && rows.is_empty() {
        println!("judgments: none");
    }
    ExitCode::SUCCESS
}

fn row_line(row: &JudgmentRow) -> String {
    let observed = row.observation.content();
    let (truth, source) = row.label.as_ref().map_or_else(
        || ("none".to_owned(), "none".to_owned()),
        |label| (label.truth().to_string(), label.label_source().to_owned()),
    );
    format!(
        "judgment: observation={} run={} iteration={} unit={} model_outcome={} label={truth} \
         label_source={source}",
        observed.observation_id,
        observed.run_id,
        observed.iteration_no.get(),
        observed.unit_id,
        observed.model_outcome,
    )
}

/// One JSON object per row: the observation record and its label (or
/// `null`), each exactly as stored.
fn row_json(row: &JudgmentRow) -> String {
    let stored = |text: String| json::parse(&text).unwrap_or(JsonValue::Null);
    JsonValue::Object(vec![
        ("observation".to_owned(), stored(row.observation.to_json())),
        (
            "label".to_owned(),
            row.label
                .as_ref()
                .map_or(JsonValue::Null, |label| stored(label.to_json())),
        ),
    ])
    .to_json_text()
}

/// `gauntlet label <observation-id> --truth pass|fail [--note <text>]`.
pub fn label(args: &[String]) -> ExitCode {
    let mut observation: Option<String> = None;
    let mut truth: Option<Truth> = None;
    let mut note: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--truth" => {
                let parsed = args.get(index + 1).and_then(|value| match value.as_str() {
                    "pass" => Some(Truth::Pass),
                    "fail" => Some(Truth::Fail),
                    _ => None,
                });
                let Some(parsed) = parsed else {
                    eprintln!("gauntlet label: --truth must be `pass` or `fail`");
                    return ExitCode::from(2);
                };
                truth = Some(parsed);
                index += 2;
            }
            "--note" => match args.get(index + 1) {
                Some(value) => {
                    note = Some(value.clone());
                    index += 2;
                }
                None => {
                    eprintln!("gauntlet label: --note requires text");
                    return ExitCode::from(2);
                }
            },
            other if other.starts_with("--") => {
                eprintln!("gauntlet label: unknown argument '{other}'");
                println!("{LABEL_USAGE}");
                return ExitCode::from(2);
            }
            other => {
                if observation.replace(other.to_owned()).is_some() {
                    eprintln!("gauntlet label: more than one observation id given");
                    return ExitCode::from(2);
                }
                index += 1;
            }
        }
    }
    let (Some(observation), Some(truth)) = (observation, truth) else {
        eprintln!("gauntlet label: an observation id and --truth pass|fail are required");
        println!("{LABEL_USAGE}");
        return ExitCode::from(2);
    };
    let context = match resolve_context(None) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("gauntlet label: the configuration did not resolve: {error}");
            return ExitCode::FAILURE;
        }
    };
    let surface = match open_operator_surface(&context) {
        Ok(surface) => surface,
        Err(error) => {
            eprintln!("gauntlet label: {error}");
            return ExitCode::FAILURE;
        }
    };
    let clock = gauntlet_adapter_agent_prime::SystemClock::new();
    match label_owner(
        surface.state.as_ref(),
        &clock,
        &observation,
        truth,
        &labelled_by(),
        note,
        bound(),
    ) {
        Ok(label) => {
            println!(
                "label: observation={} truth={} label_source={}",
                label.observation_id(),
                label.truth(),
                label.label_source()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gauntlet label: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Who is labelling: the login name when the environment names one,
/// otherwise the plain role word. Whitespace is replaced so the stored
/// token stays a single word.
fn labelled_by() -> String {
    let name = std::env::var("USER").unwrap_or_default();
    let name: String = name
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    if name.is_empty() {
        "owner".to_owned()
    } else {
        name
    }
}
