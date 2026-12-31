//! Transcript-driven dialogue agent (no audio, no LLM).
//! Input is text lines as a speech-to-text system *would* produce them.
//! Deterministic intent detection + slot filling + a booking state machine.

use std::env;
use std::fs;
use std::io::{self, BufRead};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Intent {
    Greet,
    Book,
    Cancel,
    Reschedule,
    Confirm,
    Deny,
    Help,
    ProvideInfo,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Start,
    AwaitingService,
    AwaitingDate,
    AwaitingTime,
    AwaitingName,
    Confirming,
    Done,
    Cancelled,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Slots {
    service: Option<String>,
    date: Option<String>,
    time: Option<String>,
    name: Option<String>,
    party_size: Option<u32>,
}

impl Slots {
    fn summary(&self) -> String {
        format!(
            "{} on {} at {} for {}{}",
            self.service.as_deref().unwrap_or("?"),
            self.date.as_deref().unwrap_or("?"),
            self.time.as_deref().unwrap_or("?"),
            self.name.as_deref().unwrap_or("?"),
            self.party_size
                .map(|n| format!(" (party of {n})"))
                .unwrap_or_default()
        )
    }
    fn complete(&self) -> bool {
        self.service.is_some() && self.date.is_some() && self.time.is_some() && self.name.is_some()
    }
}

const SERVICES: &[(&str, &str)] = &[
    ("haircut", "haircut"),
    ("hair cut", "haircut"),
    ("dentist", "dentist appointment"),
    ("dental", "dentist appointment"),
    ("table", "restaurant table"),
    ("dinner", "restaurant table"),
    ("lunch", "restaurant table"),
    ("doctor", "doctor appointment"),
    ("checkup", "doctor appointment"),
    ("massage", "massage"),
    ("meeting room", "meeting room"),
    ("car service", "car service"),
];

const DAYS: &[&str] = &[
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday",
];

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

fn detect_intent(raw: &str) -> Intent {
    let t = raw.to_lowercase();
    let t = t.trim();
    // Order matters: cancel/reschedule before generic "book".
    if contains_any(t, &["cancel", "never mind", "nevermind", "forget it"]) {
        return Intent::Cancel;
    }
    if contains_any(t, &["reschedule", "move my", "change my booking", "different time"]) {
        return Intent::Reschedule;
    }
    if contains_any(t, &["help", "what can you do", "options"]) {
        return Intent::Help;
    }
    if matches!(t, "yes" | "yeah" | "yep" | "correct" | "confirm" | "sounds good" | "ok" | "okay")
        || t.starts_with("yes ")
        || t.contains("that's right")
        || t.contains("thats right")
    {
        return Intent::Confirm;
    }
    if matches!(t, "no" | "nope" | "wrong" | "not correct") || t.starts_with("no ") {
        return Intent::Deny;
    }
    if contains_any(
        t,
        &["book", "reserve", "appointment", "schedule", "i need a", "i want a", "i'd like"],
    ) {
        return Intent::Book;
    }
    if contains_any(t, &["hello", "hi ", "hey", "good morning", "good afternoon"])
        || t == "hi"
    {
        return Intent::Greet;
    }
    if extract_slots(raw).complete()
        || extract_service(&t).is_some()
        || extract_date(&t).is_some()
        || extract_time(&t).is_some()
        || extract_name(raw).is_some()
    {
        return Intent::ProvideInfo;
    }
    Intent::Unknown
}

fn extract_service(t: &str) -> Option<String> {
    SERVICES
        .iter()
        .find(|(needle, _)| t.contains(needle))
        .map(|(_, label)| label.to_string())
}

fn extract_date(t: &str) -> Option<String> {
    if t.contains("tomorrow") {
        return Some("tomorrow".into());
    }
    if t.contains("today") {
        return Some("today".into());
    }
    if t.contains("next week") {
        return Some("next week".into());
    }
    for day in DAYS {
        if t.contains(day) {
            let mut c = day.chars();
            let cap = c.next().unwrap().to_uppercase().collect::<String>() + c.as_str();
            return Some(cap);
        }
    }
    // ISO-like date token, e.g. 2027-01-05
    for tok in t.split(|c: char| c.is_whitespace() || c == ',') {
        let parts: Vec<&str> = tok.split('-').collect();
        if parts.len() == 3
            && parts[0].len() == 4
            && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(tok.to_string());
        }
    }
    None
}

/// Extract a time like "3pm", "3:30 pm", "15:00", "at 3".
fn extract_time(t: &str) -> Option<String> {
    let cleaned: String = t.chars().filter(|c| *c != ',').collect();
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        let tok = tok.trim_end_matches('.');
        // 15:00 or 3:30 optionally followed by am/pm
        if let Some((h, m)) = tok.split_once(':') {
            if let (Ok(hh), Ok(mm)) = (h.parse::<u32>(), m.trim_end_matches(|c| c == 'a' || c == 'p' || c == 'm').parse::<u32>()) {
                if hh <= 23 && mm <= 59 {
                    let suffix = if tok.ends_with("am") || tok.ends_with("pm") {
                        &tok[tok.len() - 2..]
                    } else if tokens.get(i + 1).map(|s| *s) == Some("am") {
                        "am"
                    } else if tokens.get(i + 1).map(|s| *s) == Some("pm") {
                        "pm"
                    } else {
                        ""
                    };
                    return Some(format!("{hh}:{mm:02}{suffix}"));
                }
            }
        }
        // 3pm / 3am
        for suffix in ["pm", "am"] {
            if let Some(num) = tok.strip_suffix(suffix) {
                if let Ok(hh) = num.parse::<u32>() {
                    if (1..=12).contains(&hh) {
                        return Some(format!("{hh}{suffix}"));
                    }
                }
            }
        }
        // "at 3" / "at 3 pm"
        if tok == "at" {
            if let Some(next) = tokens.get(i + 1) {
                if let Ok(hh) = next.parse::<u32>() {
                    if (1..=23).contains(&hh) {
                        let suffix = match tokens.get(i + 2).map(|s| *s) {
                            Some("am") => "am",
                            Some("pm") => "pm",
                            _ => "",
                        };
                        return Some(format!("{hh}{suffix}"));
                    }
                }
            }
        }
    }
    None
}

fn extract_name(raw: &str) -> Option<String> {
    let lower = raw.to_lowercase();
    for marker in ["my name is ", "name is ", "i am ", "i'm ", "this is "] {
        if let Some(pos) = lower.find(marker) {
            let rest = &raw[pos + marker.len()..];
            let name: Vec<&str> = rest
                .split_whitespace()
                .take_while(|w| w.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false))
                .take(2)
                .collect();
            if !name.is_empty() {
                let joined = name.join(" ").trim_matches(|c: char| !c.is_alphabetic() && c != ' ').to_string();
                // Reject obvious non-names captured after "i am".
                let first = joined.split_whitespace().next().unwrap_or("").to_lowercase();
                if !matches!(first.as_str(), "looking" | "calling" | "here" | "trying" | "a" | "the") {
                    return Some(joined);
                }
            }
        }
    }
    None
}

fn extract_party_size(t: &str) -> Option<u32> {
    let tokens: Vec<&str> = t.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        if matches!(*tok, "for" | "party" | "of" | "people") {
            if let Some(next) = tokens.get(i + 1) {
                if let Ok(n) = next.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>() {
                    if (1..=50).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
        let word_num = match *tok {
            "two" => Some(2),
            "three" => Some(3),
            "four" => Some(4),
            "five" => Some(5),
            "six" => Some(6),
            _ => None,
        };
        if let Some(n) = word_num {
            if tokens.get(i + 1).map(|s| *s) == Some("people") {
                return Some(n);
            }
        }
    }
    None
}

fn extract_slots(raw: &str) -> Slots {
    let t = raw.to_lowercase();
    Slots {
        service: extract_service(&t),
        date: extract_date(&t),
        time: extract_time(&t),
        name: extract_name(raw),
        party_size: extract_party_size(&t),
    }
}

#[derive(Debug)]
struct Agent {
    state: State,
    slots: Slots,
    turns: usize,
    fallbacks: usize,
}

impl Agent {
    fn new() -> Self {
        Agent { state: State::Start, slots: Slots::default(), turns: 0, fallbacks: 0 }
    }

    fn merge(&mut self, found: Slots) {
        if found.service.is_some() { self.slots.service = found.service; }
        if found.date.is_some() { self.slots.date = found.date; }
        if found.time.is_some() { self.slots.time = found.time; }
        if found.name.is_some() { self.slots.name = found.name; }
        if found.party_size.is_some() { self.slots.party_size = found.party_size; }
    }

    /// Ask for the first missing slot, or move to confirmation.
    fn next_prompt(&mut self) -> String {
        if self.slots.service.is_none() {
            self.state = State::AwaitingService;
            "What would you like to book? (haircut, dentist, doctor, table, massage, meeting room)".into()
        } else if self.slots.date.is_none() {
            self.state = State::AwaitingDate;
            "Which day? (e.g. today, tomorrow, Friday, 2027-01-05)".into()
        } else if self.slots.time.is_none() {
            self.state = State::AwaitingTime;
            "What time? (e.g. 3pm or 15:00)".into()
        } else if self.slots.name.is_none() {
            self.state = State::AwaitingName;
            "Whose name should I put it under?".into()
        } else {
            self.state = State::Confirming;
            format!("Please confirm: {}. Say yes to book, or no to change it.", self.slots.summary())
        }
    }

    fn handle(&mut self, raw: &str) -> String {
        self.turns += 1;
        let intent = detect_intent(raw);
        let found = extract_slots(raw);

        // In AwaitingName, a bare reply is treated as the name.
        if self.state == State::AwaitingName && found.name.is_none() && intent != Intent::Cancel {
            let candidate = raw.trim().trim_matches(|c: char| c == '.' || c == ',');
            if !candidate.is_empty()
                && candidate.split_whitespace().count() <= 3
                && candidate.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '-')
            {
                self.slots.name = Some(candidate.to_string());
                return self.next_prompt();
            }
        }

        match intent {
            Intent::Cancel => {
                self.state = State::Cancelled;
                "Okay, cancelled. Nothing has been booked.".into()
            }
            Intent::Help => {
                "I can book a haircut, dentist/doctor appointment, table, massage or meeting room. Try: 'Book a table tomorrow at 7pm for 4 people, my name is Sam'.".into()
            }
            Intent::Greet if self.state == State::Start => {
                self.state = State::AwaitingService;
                "Hello! I can help you book something. What would you like to book?".into()
            }
            Intent::Reschedule => {
                self.slots.date = None;
                self.slots.time = None;
                self.merge(found);
                format!("Sure, let's reschedule. {}", self.next_prompt())
            }
            Intent::Confirm if self.state == State::Confirming && self.slots.complete() => {
                self.state = State::Done;
                format!("Booked: {}. A confirmation would be sent to you now.", self.slots.summary())
            }
            Intent::Deny if self.state == State::Confirming => {
                // Keep service, clear the rest so the user can redo details.
                let service = self.slots.service.clone();
                self.slots = Slots { service, ..Slots::default() };
                format!("No problem, let's redo the details. {}", self.next_prompt())
            }
            Intent::Book | Intent::ProvideInfo | Intent::Greet | Intent::Confirm | Intent::Deny => {
                self.merge(found);
                self.next_prompt()
            }
            Intent::Unknown => {
                self.fallbacks += 1;
                if self.state == State::Start {
                    "Sorry, I didn't catch that. I can help book an appointment or a table — what would you like?".into()
                } else {
                    format!("Sorry, I didn't understand that. {}", self.next_prompt())
                }
            }
        }
    }
}

fn run_script(lines: &[String]) -> Agent {
    let mut agent = Agent::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        println!("User : {line}");
        let reply = agent.handle(line);
        println!("Agent: {reply}");
        println!("       [state={:?} slots={}]", agent.state, agent.slots.summary());
        if matches!(agent.state, State::Done | State::Cancelled) {
            break;
        }
    }
    println!(
        "\nOutcome: state={:?} turns={} fallbacks={} booking={}",
        agent.state, agent.turns, agent.fallbacks, agent.slots.summary()
    );
    agent
}

fn demo_script() -> Vec<String> {
    [
        "Hello",
        "I'd like to book a table for dinner",
        "Tomorrow at 7pm for 4 people",
        "My name is Venkat",
        "Yes",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    println!("voice-agent — transcript-driven booking demo (text only, no audio/LLM)\n");
    if args.iter().any(|a| a == "--stdin") {
        let stdin = io::stdin();
        let lines: Vec<String> = stdin.lock().lines().map_while(Result::ok).collect();
        run_script(&lines);
    } else if let Some(path) = args.first() {
        match fs::read_to_string(path) {
            Ok(text) => run_script(&text.lines().map(|s| s.to_string()).collect::<Vec<_>>()),
            Err(e) => {
                eprintln!("could not read {path}: {e}");
                std::process::exit(2);
            }
        };
    } else {
        run_script(&demo_script());
        println!("\nTip: `cargo run -- --stdin` reads transcript lines; `cargo run -- script.txt` reads a file.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_intents_and_slots() {
        assert_eq!(detect_intent("please cancel that"), Intent::Cancel);
        assert_eq!(detect_intent("book a haircut"), Intent::Book);
        let s = extract_slots("Book a dentist appointment on Friday at 3:30 pm, my name is Asha Rao");
        assert_eq!(s.service.as_deref(), Some("dentist appointment"));
        assert_eq!(s.date.as_deref(), Some("Friday"));
        assert_eq!(s.time.as_deref(), Some("3:30pm"));
        assert_eq!(s.name.as_deref(), Some("Asha Rao"));
    }

    #[test]
    fn full_booking_flow_reaches_done() {
        let mut a = Agent::new();
        a.handle("Hello");
        a.handle("I want a haircut tomorrow");
        assert_eq!(a.state, State::AwaitingTime);
        a.handle("at 10am");
        assert_eq!(a.state, State::AwaitingName);
        a.handle("Sam Lee");
        assert_eq!(a.state, State::Confirming);
        let reply = a.handle("yes");
        assert_eq!(a.state, State::Done);
        assert!(reply.contains("haircut"));
    }

    #[test]
    fn deny_at_confirmation_restarts_details_and_cancel_works() {
        let mut a = Agent::new();
        a.handle("Book a table today at 7pm, my name is Sam");
        assert_eq!(a.state, State::Confirming);
        a.handle("no");
        assert_eq!(a.state, State::AwaitingDate);
        a.handle("cancel");
        assert_eq!(a.state, State::Cancelled);
    }

    #[test]
    fn time_and_party_extraction() {
        assert_eq!(extract_time("at 15:00").as_deref(), Some("15:00"));
        assert_eq!(extract_time("around 3pm").as_deref(), Some("3pm"));
        assert_eq!(extract_party_size("a table for 4 people"), Some(4));
        assert_eq!(extract_party_size("for four people"), Some(4));
    }
}
