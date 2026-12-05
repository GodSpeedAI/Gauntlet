# How-To: Turn On Shadow Judging With Claude

This guide turns on shadow judging in a project, with Claude Haiku as the
judge. Shadow judging records what a model would have decided about each claim
that a deterministic check (a compiler, a test, an exit code) already decided.
The model's verdict is stored next to the real one and never changes the
outcome. The records let you measure how often the model agrees with the
instruments before you trust it to decide anything.

---

## Before you start

- Gauntlet 0.1.4 or later (`gauntlet --version`). Earlier versions have no
  shadow timing settings and no `gauntlet judgments` command.
- Claude Code installed and logged in (`claude --version`). Each judgment is
  one `claude -p` call billed to that login.
- Know what the change affects:
  - The judge runs as the **verifier role**. The same runner also decides the
    claims that no instrument can decide. Setting the verifier to Haiku makes
    Haiku the deciding model for those claims too, not only the shadow.
  - `GAUNTLET_CLI_AGENT_CMD` is one setting for the whole process. If your
    builders also use `cli-agent`, they get the judge command below, which
    only allows reading and writing files. In that case, give the builders a
    different runner (`prime-agent`, `tty-agent`) or skip this setup.

---

## Procedure

### Step 1: Install the judge wrapper

Gauntlet's command template needs each placeholder (`{model}`,
`{prompt_file}`, `{result_path}`) to be a whole word in the command. It
refuses a placeholder written inside other text, such as a prompt sentence.
This wrapper takes the three values as plain arguments and builds the prompt
itself. Save it as `~/.local/bin/gauntlet-claude-judge` (any directory on
`PATH` works) and make it executable with `chmod +x`:

```bash
#!/usr/bin/env bash
# Gauntlet cli-agent runner for the verifier role (shadow and model-rung judging).
# GAUNTLET_CLI_AGENT_CMD='gauntlet-claude-judge {model} {prompt_file} {result_path}'
set -euo pipefail
if [[ $# -ne 3 ]]; then
  echo "usage: gauntlet-claude-judge <model> <prompt_file> <result_path>" >&2
  exit 2
fi
model=$1 prompt_file=$2 result_path=$3
[[ -r "$prompt_file" ]] || { echo "gauntlet-claude-judge: cannot read $prompt_file" >&2; exit 2; }
mkdir -p "$(dirname "$result_path")"
# No MCP servers, slash commands or saved sessions: a judgment needs only Read and Write.
exec claude -p --model "$model" \
  --permission-mode acceptEdits \
  --strict-mcp-config --disable-slash-commands --no-session-persistence \
  --tools Read Write \
  --add-dir "$(dirname "$prompt_file")" --add-dir "$(dirname "$result_path")" \
  -- "Read the file $prompt_file and follow its instructions exactly. Write your result to $result_path and nothing else."
```

Notes on the flags:

- The `--` before the prompt is required. Without it, `claude` reads the
  prompt as another `--add-dir` value and exits with "Input must be provided".
- `--tools Read Write` is the whole tool set. The judge cannot run commands,
  so a hostile prompt in the evidence cannot make it act on your machine.
- Your own Claude Code hooks still run on each call. `--bare` would skip them,
  but it only accepts `ANTHROPIC_API_KEY`. It never reads a subscription
  login.

### Step 2: Configure `GAUNTLET.md`

Add the verifier binding and turn shadow mode on in the front matter:

```yaml
---
runners:
  by_role:
    verifier: { runner: cli-agent, model: claude-haiku-5-5 }
verification:
  model_shadow: true
---
```

Keep the defaults for `model_shadow_poll_interval_secs` (5) and
`model_shadow_window_secs` (100) unless judgments time out. A Haiku judgment
takes about 20 seconds. See
[configuration](../reference/configuration.md) for both keys.

### Step 3: Point the CLI runner at the wrapper

In the environment Gauntlet runs in (for example your shell profile):

```sh
export GAUNTLET_CLI_AGENT_CMD='gauntlet-claude-judge {model} {prompt_file} {result_path}'
```

### Step 4: Check the setup

```sh
gauntlet doctor        # expect: role 'verifier' configured (runner name present, with model binding)
gauntlet agent doctor  # expect: cli-agent: ready - command template from GAUNTLET_CLI_AGENT_CMD parses
```

`agent doctor` only checks that the template parses. To check that Claude
answers, run one judgment by hand:

```sh
d=$(mktemp -d)
printf 'Write exactly {"verdict":"PASS","rationale":"smoke test"} to the result file.\n' > "$d/prompt.md"
gauntlet-claude-judge claude-haiku-5-5 "$d/prompt.md" "$d/out/result.json"
cat "$d/out/result.json"
```

The last command should print the JSON line.

### Step 5: Run and read the judgments

Run Gauntlet as usual. Every claim a deterministic check decides now also gets
a recorded model verdict:

```sh
gauntlet judgments --run <run-id>   # one line per verdict, with its label
gauntlet judgments --unlabelled     # verdicts that have no label yet
```

A verdict on a claim that an instrument decided PASS or FAIL is labelled
automatically (`deterministic:<instrument>`). For the rest, record the true
answer yourself:

```sh
gauntlet label <observation-id> --truth pass|fail [--note <text>]
```

Labels can't be changed. A second label on the same observation is refused.
See [`gauntlet judgments`](../reference/cli.md#gauntlet-judgments) and
[`gauntlet label`](../reference/cli.md#gauntlet-label).

---

## Turning it off

Set `verification.model_shadow: false` (or delete the line). Recorded
judgments and labels stay in the store. To stop using Haiku as the deciding
model as well, remove the `runners.by_role.verifier` entry.

---

## Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `agent doctor` rejects the template | A placeholder is joined to other text. Each placeholder must be its own word, as in Step 3. |
| `Input must be provided either through stdin or as a prompt argument` | The wrapper is missing the `--` before the prompt. |
| Judgments show `ERROR` or time out | Run the Step 4 smoke test. If Claude is slow, raise `model_shadow_window_secs`. |
| Builders can't run commands | They are also on `cli-agent` and picked up the judge command. See "Before you start". |
