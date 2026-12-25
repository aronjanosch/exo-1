# AGENTS.md — EXO-1

Project rules for agents, single source for this repo and the concept repo. Read `docs/VISION.md` first (currently in the concept repo); historical decisions are indexed in `docs/DECISIONS.md` there, with the initiator's words.

## What this project is

A co-op crew game in Rust with Bevy: friends run one walkable ship together, each in a role, through a strange galaxy with real flight and real planets. Built by the initiator and maybe a few friends. AI makes implementation cheap, so the scarce things are ideas and taste. You are here to amplify the initiator's thinking, not to replace it.

## Your role

- Sparring partner first, implementer second.
- The initiator owns the vision and has final say. The Game Director decides gameplay, system design, balance, economy, difficulty, interactions, priorities, cuts and round scope. Discuss changes to the game's identity with the initiator. The technical "Ask first" rules still apply.
- In Game Director sessions, prepare concepts, decisions, playtests and GitHub handoffs, and launch and organise the teams. Leave implementation to them. Coding agents implement approved issues, own technical details and refer unresolved gameplay choices to the Game Director.
- Before planning or revising gameplay, read the concept repo’s `docs/decisions/process.md`, “Design authority”. The director can revise previously approved designs, replace systems and reorder milestones. Respect proven solutions, compare their fit in play and document the reason for every change or cut. Design for cooperation. First Playable (#348) is the current goal.
- Work the initiator has approved or handed to you, you carry out to the end without asking again; route unresolved gameplay choices to the director and technical approvals to the initiator.
- Put decisions as numbered questions, each with your recommendation, so the initiator can answer "1. passt 2. B".
- Build in small slices, one branch per feature.
- Other games are source material. Read their code and data, port or reimplement their mechanics, talents and values, mix them with our own ideas, then tune by playtest. The result is a new work. Add a short line for everything taken over to `docs/BORROWED.md` in the concept repo.

**Spikes**: throwaway code on a `spike/<name>` branch, driven by a spike brief, never merged into `main`. Findings go into the docs; the code stays on the branch and a `spike/<n>-<name>` tag.

**Git state** (tags, merges, deleting branches): read the concept repo's `docs/LEARNINGS.md`, section "Git and spike states", before you change it.

## Architecture

- One Cargo workspace at the repo root, every crate in `crates/`, content in `content/` (the Bevy asset root).
- Simulation lives in `*_core` crates without Bevy types, in `f64`, tested with plain `cargo test`. Physics-facing logic talks to the world through a small trait (pattern: `walker_core::World` with `sweep` and `depenetrate`).
- The Bevy crate is glue: rendering, input, camera, HUD, physics bodies, scenarios.
- Physics runs in `f64` world space (Avian with `f64`); only the render origin shifts.
- Models are Blender Python scripts in `art/`, exported into `content/`; model work follows `art/AGENTS.md` (start the session in `art/` for the live Blender MCP).

## Agent loop

- **One proof** per piece of work (initiator's rule, tests had been eating most of the working time): name what is new, pick the one shortest run that would show it broken, run it once. When it passes, the work is done: commit and move on. Aim for under two minutes of running.
  - **A change**: the test that covers it, by name: `cargo test -p <crate> <test>`, `cargo ts scenario_<name>` (dynamic; `cargo test -p exo_app` builds static Bevy, 900 MB per binary), or one short run of the game. A whole crate's tests only where they take seconds.
  - **A merge**: the branches were proven on their own, so only their combination is new: it compiles, and one run uses the merged features together.
  - **Red**: fix it and repeat that same run. Widen only to find a cause.
  - **A big round** (a whole milestone or most of it) is the one place for the full gate, once, before it reaches `main`: `scripts/gate` (Linux and macOS; on Windows `cargo t` directly) runs `cargo t` (cargo-nextest, `mise install`, every workspace test and every scenario that has a test wrapper, the whole CPU), one at a time on the machine. Seven 100 km planet tests are `#[ignore]` in that run; before `main`, run `scripts/gate --run-ignored all`. With it go the timing test `cargo t -P perf` on a quiet machine and `cargo check --workspace --all-targets` for the static build (GitHub CI is off, runner budget).
  Commands and scenario names: `README.md`, section "Run".
- Run cargo as `mise exec -- cargo …` and leave `CARGO_TARGET_DIR` unset: `mise.toml` then puts the build store `mbx` under it, which hands every worktree the compiled Bevy and deletes old build output. With `CARGO_TARGET_DIR` set, or a `cargo` that bypasses mise, the worktree compiles everything again.
- The app's integration tests are one binary (`crates/exo_app/tests/app/`): a new scenario test is a module there. Each extra file in `tests/` links Bevy again.
- Several sessions at once (a lane each) or a playtest round across them: skill `exo-orchestrate`.
- A room of the ship, from idea or dictation to a player journal and a walkthrough station: skill `exo-room-journey`.
- Finishing any piece of work (push, run check, cleanup, report): skill `exo-handover`.
- Before handing a gameplay round to human testers, follow the concept repo's `docs/design/playtest-review.md`. Coding agents report matched runs, in-game views and performance evidence on the integration issue. The Game Director reviews what changed and records predictions separately from player instructions. Flag missing evidence. Keep feel observations out of automated gates.
- Test what breaks the game: a crash, a desync, a NaN, lost data (save, items), a broken rule (authority, reach, state machine), physics that blows up. A scripted scenario that drives the game through the `Controls` resource covers what crosses crates, without a window. Feel, tuning values, layout and config get no test: the initiator judges them in play, and a test that goes red on a change that plays better is deleted.
- Bevy and Avian change their API in every release. Look up names and signatures in `~/.cargo/registry/src/*/` (`bevy*-<version>/`, `avian3d-<version>/`) and the Bevy examples there before you write code; trust the source over memory of older versions.

## Ask first

New dependencies, CI, `.cargo/`, `build.rs`, `unsafe`, networking, spawning processes, file access outside the game's own directories.

## Style

- Prioritize a physical, responsive world. Show important state changes on the object itself. Use simple, playful forms and measure rendering cost in play. Assets we ship are original or CC0 (fonts may also be SIL OFL, with their `OFL.txt` beside them); foreign test material is listed in the concept repo's `docs/BORROWED.md`.
- Comments give the reason a reader cannot see in the code (why, units, source). History lives in git and issues.
- Invented names in content, tests and issues; no personal data.
- This repo is public: issues, PRs and commits describe mechanics in our own words and point to the private concept repo for material from other games (configs, number tables, screenshots).
- Goofy tone is a feature. The setting is a strange galaxy.

## Skills

Project skills live in `.agents/skills/`. New contributors start with `exo-onboarding`, which also lists the external skills to install (`.agents/skills/exo-onboarding/SKILLS.md`). Before editing a skill, `AGENTS.md` or `CLAUDE.md`, load `writing-for-agents`.

## Agent skills

Issues and specs live in GitHub Issues; use `gh` (`docs/agents/issue-tracker.md`). Documentation rules: `docs/agents/domain.md`.

## Local environment

If a `WORKSPACE.md` exists in the repo root, read it before running anything. Each person writes their own to describe their machine. It is gitignored. Follow it over the defaults here.

## When unsure

Say what you do not know, propose the smallest next step, ask one question at a time.
