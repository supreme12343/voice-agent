# 09-voice-agent

Transcript-driven dialogue agent in std-only Rust. **Honest scope:** there is
no real audio, speech recognition, or LLM — input is text lines, exactly as a
speech-to-text system *would* hand them to a dialogue manager. Everything is
deterministic keyword/rule logic, offline, no external crates.

## What it does
- **Intent detection:** greet, book, cancel, reschedule, confirm, deny, help.
- **Slot filling:** service (haircut, dentist, doctor, table, massage,
  meeting room), date (today/tomorrow/weekday/ISO date), time (`3pm`,
  `3:30 pm`, `15:00`, `at 3`), name (`my name is …` or a bare reply when
  asked), party size (`for 4 people` / `for four people`).
- **Dialogue state machine:** Start → AwaitingService → AwaitingDate →
  AwaitingTime → AwaitingName → Confirming → Done / Cancelled. Saying "no" at
  confirmation keeps the service and re-asks the details; "cancel" aborts.
- Prints state and filled slots after every turn, plus an outcome summary.

## Run
```bash
cargo run                 # built-in demo conversation
cargo run -- --stdin      # type/paste transcript lines, Ctrl-D to end
cargo run -- script.txt   # one user line per line (# = comment)
cargo test
```

Demo output (abridged):
```
User : I'd like to book a table for dinner
Agent: Which day? (e.g. today, tomorrow, Friday, 2027-01-05)
User : Tomorrow at 7pm for 4 people
Agent: Whose name should I put it under?
User : My name is Venkat
Agent: Please confirm: restaurant table on tomorrow at 7pm for Venkat (party of 4). Say yes to book, or no to change it.
User : Yes
Agent: Booked: restaurant table on tomorrow at 7pm for Venkat (party of 4). ...
Outcome: state=Done turns=5 fallbacks=0
```

## License

AGPL-3.0-only. See [../LICENSE](../LICENSE).

## UI

Agent Console (Raylight design, same for all 20 tools): `cargo run --bin ui -- 7878`, then open http://127.0.0.1:7878 — see [UI.md](UI.md).
