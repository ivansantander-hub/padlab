use serde_json::json;

use super::rules::{Verdict, is_secret, judge};
use super::*;

fn agent_with(skills: &[&str]) -> Agent {
    Agent {
        skills: skills.iter().map(ToString::to_string).collect(),
        ..Agent::default()
    }
}

fn verdict(saved: &Saved, skills: &[&str], granted: &[&str], tool: &str, input: &Value) -> Verdict {
    let granted: Vec<String> = granted.iter().map(ToString::to_string).collect();
    judge(saved, &agent_with(skills), &granted, tool, input)
}

const CHROME: &str = "mcp__claude-in-chrome__";

#[test]
fn reading_never_asks() {
    let saved = Saved::default();
    let scroll = json!({"action": "scroll"});
    for (tool, input) in [
        ("WebSearch", json!({"query": "hoteles"})),
        ("Read", json!({"file_path": "/tmp/a.txt"})),
        ("Bash", json!({"command": "ls -la ~/Documents"})),
        (&format!("{CHROME}navigate"), json!({"url": "https://a.co"})),
        (&format!("{CHROME}computer"), scroll),
        ("mcp__studio__get_post_results", json!({})),
        ("mcp__claude_ai_Notion__notion-search", json!({})),
    ] {
        assert_eq!(
            verdict(&saved, &[], &[], tool, &input),
            Verdict::Yes,
            "{tool}"
        );
    }
}

#[test]
fn a_yes_counts_for_the_rest_of_the_task_but_not_for_what_cannot_be_undone() {
    let saved = Saved::default();
    let click = json!({"action": "left_click"});
    let computer = format!("{CHROME}computer");
    let ask = verdict(&saved, &["browser"], &[], &computer, &click);
    assert!(matches!(ask, Verdict::Ask { family: Some(f), .. } if f == "browser"));
    let again = verdict(&saved, &["browser"], &["browser"], &computer, &click);
    assert_eq!(again, Verdict::Yes);
    let remove = json!({"command": "rm -rf fotos"});
    let ask = verdict(&saved, &["code"], &["code"], "Bash", &remove);
    assert!(matches!(ask, Verdict::Ask { family: None, .. }));
    for command in [
        "ls; touch a",
        "ls > a",
        "ls $(touch a)",
        "touch a",
        "ls\ntouch a",
    ] {
        let ask = verdict(&saved, &["code"], &[], "Bash", &json!({"command": command}));
        assert!(matches!(ask, Verdict::Ask { .. }), "{command}");
    }
    let send = "mcp__claude_ai_Gmail__send_message";
    let ask = verdict(&saved, &[], &["claude_ai_Gmail"], send, &json!({}));
    assert!(matches!(ask, Verdict::Ask { family: None, .. }));
}

#[test]
fn the_mode_of_a_skill_decides() {
    let mut saved = Saved::default();
    let mut set = |mode, on| {
        let files = saved.skills.iter_mut().find(|s| s.id == "files");
        let files = files.expect("it is one of the first");
        (files.mode, files.on) = (mode, on);
        let write = json!({"file_path": "/tmp/a.txt"});
        verdict(&saved, &["files"], &[], "Write", &write)
    };
    assert_eq!(set(Mode::Act, true), Verdict::Yes);
    assert!(matches!(set(Mode::Ask, true), Verdict::Ask { .. }));
    assert!(matches!(set(Mode::Look, true), Verdict::No(_)));
    assert!(matches!(set(Mode::Act, false), Verdict::No(_)));
    set(Mode::Act, true);
    // One it was not given asks, whatever its mode.
    let write = json!({"file_path": "/tmp/a.txt"});
    let ask = verdict(&saved, &["research"], &[], "Write", &write);
    assert!(matches!(ask, Verdict::Ask { .. }));
    // Even one that acts asks before what cannot be undone.
    let code = saved.skills.iter_mut().find(|s| s.id == "code");
    code.expect("it is one of the first").mode = Mode::Act;
    let push = json!({"command": "git push --force"});
    let ask = verdict(&saved, &["code"], &[], "Bash", &push);
    assert!(matches!(ask, Verdict::Ask { family: None, .. }));
}

#[test]
fn nobody_looks_at_what_is_private() {
    let saved = Saved {
        private: vec!["Banco Ejemplo".into(), " ".into()],
        ..Saved::default()
    };
    assert!(saved.is_private("Inicio — Banco Ejemplo"));
    assert!(!saved.is_private("Noticias"));
    let nested = json!({"actions": [{"input": {"text": "abre banco ejemplo"}}]});
    let tool = format!("{CHROME}browser_batch");
    assert!(matches!(
        verdict(&saved, &[], &[], &tool, &nested),
        Verdict::No(_)
    ));
}

#[test]
fn passwords_are_not_remembered() {
    for secret in [
        "Mi contraseña es gato",
        "la clave del wifi es 1234",
        "tarjeta 4111 1111 1111 1111",
        "sk4f8a9d7c6b5e4f3a2b1c0d9",
    ] {
        assert!(is_secret(secret), "{secret}");
    }
    for note in [
        "Prefieres respuestas cortas",
        "Tu mercado es en https://ejemplo.com/tiendas/2026/centro-comercial",
        "«Mi música» es Spotify",
    ] {
        assert!(!is_secret(note), "{note}");
    }
}

#[test]
fn what_an_agent_learns_becomes_a_skill_that_asks() {
    let said = r#"Listo.
{"name":"After Effects","about":"Animaciones","way":"direct","guide":"Use aerender."}"#;
    let skill = skills::learned("after effects", said).expect("it is one");
    assert_eq!(
        (skill.id.as_str(), skill.way),
        ("after-effects", Way::Direct)
    );
    assert_eq!((skill.mode, skill.on), (Mode::Ask, true));
    assert_eq!(skills::learned("x", "No pude"), None);
    let own = r#"{"name":"Files","way":"direct","guide":"x"}"#;
    assert_eq!(
        skills::learned("files", own),
        None,
        "it does not replace a first one"
    );
}

#[test]
fn a_skill_of_claude_is_read_from_its_file() {
    let text = "---\nname: my-skill\ndescription: \"Does things\"\n---\n# Body";
    let skill = skills::described(text).expect("it has a name");
    assert_eq!(
        (skill.name.as_str(), skill.about.as_str()),
        ("my-skill", "Does things")
    );
    assert!(skill.guide.contains("my-skill"));
    assert_eq!(skills::described("# No head"), None);
}

#[test]
fn what_was_at_work_can_go_on_after_a_restart() {
    let mut saved = Saved::default();
    saved.skills.retain(|s| s.id != "files");
    saved.agents.push(Agent {
        state: State::Working,
        session: Some("a".into()),
        ..Agent::default()
    });
    let text = serde_json::to_string(&saved).expect("it is written");
    let mut read: Saved = serde_json::from_str(&text).expect("it is read");
    read.settle();
    assert_eq!(read.agents[0].state, State::Stopped);
    assert!(
        read.skill("files").is_some(),
        "a new skill arrives by itself"
    );
}

/// The brain is one for the whole program, so what uses it goes in one test.
#[test]
fn an_agent_from_beginning_to_end() {
    use remote::{Command, Outcome, Remote};
    let title = start(
        "Comparar hoteles",
        "Compara hoteles",
        &["research".into(), "nope".into()],
    );
    assert_eq!(title, "Comparar hoteles");
    let find = |title: &str| {
        let list = view().saved.agents;
        list.into_iter()
            .find(|a| a.title == title)
            .expect("it is there")
    };
    let agent = find(&title);
    assert_eq!((agent.state, agent.skills.len()), (State::Queued, 1));
    let id = agent.id;

    // It asks two things, one after the other.
    let two = json!({"questions": [
        {"question": "¿Qué tono?", "options": [{"label": "Serio"}, {"label": "Cercano"}]},
        {"question": "¿Cuántos?", "options": [{"label": "Tres"}, {"label": "Cinco"}]},
    ]});
    wants(id, "r1", "AskUserQuestion", &two);
    assert_eq!(find(&title).state, State::Asks);
    assert!(matches!(card(), Some(Card::Ask { ready: false, .. })));
    reply(id, "el cercano");
    assert_eq!(view().asks[&id].text, "¿Cuántos?");
    step(id, 5);
    assert_eq!(view().asks[&id].at, 1);
    refuse(id);
    assert!(
        view().asks.contains_key(&id),
        "a question left for later waits"
    );
    assert!(!matches!(card(), Some(Card::Ask { .. })));
    reply(id, "la primera");
    assert!(!view().asks.contains_key(&id));

    // Stopped, and told to go on.
    stop(id);
    assert_eq!(find(&title).state, State::Stopped);
    tell(id, "Ahora en Santa Marta");
    assert_eq!(find(&title).state, State::Queued);

    // The panel.
    let mut remote = Remote {
        id: Some(id),
        ..Remote::default()
    };
    let press = |remote: &mut Remote, control| {
        let keys = crate::panel::Keys {
            pressed: &[control],
            ..Default::default()
        };
        remote.input(&view(), &keys)
    };
    use crate::input::Control;
    assert_eq!(press(&mut remote, Control::Y), Outcome::Listen(None));
    assert_eq!(press(&mut remote, Control::A), Outcome::Stay);
    assert!(remote.open);
    assert_eq!(press(&mut remote, Control::Y), Outcome::Listen(Some(id)));
    assert_eq!(
        press(&mut remote, Control::X),
        Outcome::Do(Command::Stop(id))
    );
    stop(id);
    assert_eq!(
        press(&mut remote, Control::A),
        Outcome::Do(Command::GoOn(id))
    );
    assert_eq!(press(&mut remote, Control::B), Outcome::Stay);
    assert_eq!(
        press(&mut remote, Control::X),
        Outcome::Do(Command::Dismiss(id))
    );
    // Its conversation scrolls.
    change(|b| {
        let agent = b.saved.agents.iter_mut().find(|a| a.id == id);
        agent.expect("it is there").said = "Uno\n\n`dos`\n\nhttps://a.co".into();
    });
    press(&mut remote, Control::A);
    let chat = remote.chat.clone().expect("it has what to read");
    if let Ok(mut laid) = chat.laid.lock() {
        laid.page = chat.page.as_ref().map_or(0, crate::panel::page_id);
        laid.reach = 500.0;
    }
    let up = crate::panel::Keys {
        moved: -1,
        ..Default::default()
    };
    remote.input(&view(), &up);
    let scroll = remote.chat.as_ref().map(|c| c.scroll);
    assert!(scroll.is_some_and(|s| s > 0.0 && s < 500.0), "{scroll:?}");
    assert_eq!(press(&mut remote, Control::B), Outcome::Stay);
    assert!(!remote.open && remote.chat.is_none());
    dismiss(id);
    assert!(view().saved.agents.iter().all(|a| a.id != id));
    remote.input(&view(), &crate::panel::Keys::default());
    assert!(!remote.open, "the one that was open has gone");

    // Memory.
    assert!(remember(About::You, "Prefieres respuestas cortas"));
    assert!(remember(About::You, "prefieres respuestas cortas."));
    let same = |n: &&Note| n.text.to_lowercase().contains("cortas");
    let notes = view().saved.notes;
    assert_eq!(
        notes.iter().filter(same).count(),
        1,
        "said twice, kept once"
    );
    assert!(told().contains("respuestas cortas"));
    forget(notes.iter().find(same).expect("it is kept").id);
    assert!(!told().contains("respuestas cortas"));
}

/// Sends an agent for real: `cargo test -- --ignored an_agent_for_real --nocapture`.
#[test]
#[ignore = "uses the account"]
fn an_agent_for_real() {
    let saved = Saved::default();
    let id = change(|b| {
        let agent = Agent {
            id: 77,
            title: "Prueba".into(),
            skills: vec!["research".into()],
            state: State::Working,
            at: now(),
            ..Agent::default()
        };
        let task = "Pregúntame con AskUserQuestion si prefiero rojo o azul, y después responde \
                    solo con el color en mayúsculas.";
        let worker = worker::Worker::start(&agent, &saved, task).expect("claude starts");
        b.workers.insert(77, worker);
        b.saved.agents.push(agent);
        77
    });
    let wait = |until: &dyn Fn(&View) -> bool| {
        let since = Instant::now();
        while !until(&view()) {
            assert!(since.elapsed() < Duration::from_secs(90), "{:?}", view());
            std::thread::sleep(Duration::from_millis(100));
        }
        since.elapsed()
    };
    println!("asks after {:?}", wait(&|v| v.asks.contains_key(&id)));
    println!("{:?}", view().asks[&id]);
    reply(id, "el azul");
    let over = |v: &View| {
        v.saved
            .agents
            .iter()
            .any(|a| a.id == id && a.state.is_over())
    };
    println!("ends after {:?}", wait(&over));
    let agent = view().saved.agents.into_iter().find(|a| a.id == id);
    println!("{agent:?}");
    assert!(agent.is_some_and(|a| a.said.contains("AZUL")));
}

#[test]
fn the_conversation_with_x_is_the_first_row_and_x_talks_to_it() {
    use crate::input::Control;
    use remote::{Command, Outcome, Remote};
    let agent = |id, state| Agent {
        id,
        state,
        ..Agent::default()
    };
    let mut view = View {
        saved: Saved {
            agents: vec![agent(1, State::Asks)],
            ..Saved::default()
        },
        asks: HashMap::new(),
        voice: Some(agent(VOICE, State::Failed)),
    };
    let ids: Vec<u64> = view.rows().iter().map(|a| a.id).collect();
    assert_eq!(ids, [VOICE, 1]);
    let mut second = Remote::default();
    second.choose(&view, 1);
    assert_eq!((second.id, second.row(&view)), (Some(1), 1));

    let press = |remote: &mut Remote, view: &View, control| {
        let keys = crate::panel::Keys {
            pressed: &[control],
            ..Default::default()
        };
        remote.input(view, &keys)
    };
    let mut remote = Remote::default();
    let talk = Outcome::Listen(Some(VOICE));
    assert_eq!(press(&mut remote, &view, Control::X), talk);
    assert_eq!(press(&mut remote, &view, Control::Y), Outcome::Listen(None));
    assert_eq!(press(&mut remote, &view, Control::A), Outcome::Stay);
    assert!(remote.open);
    // It is never taken away nor stopped by X, and Y talks to it too.
    assert_eq!(press(&mut remote, &view, Control::X), talk);
    assert_eq!(press(&mut remote, &view, Control::Y), talk);
    // Left half done, A says to go on.
    let go_on = Outcome::Do(Command::GoOn(VOICE));
    assert_eq!(press(&mut remote, &view, Control::A), go_on);
    // What waits for a yes is answered there.
    view.voice = Some(agent(VOICE, State::Asks));
    view.asks.insert(
        VOICE,
        Ask {
            text: "¿Cerrar Word?".into(),
            options: vec!["Sí".into(), "No".into()],
            at: 0,
            why: Why::Order,
            since: Instant::now(),
            later: false,
        },
    );
    press(&mut remote, &view, Control::Right);
    let no = Outcome::Do(Command::Answer(VOICE, 1));
    assert_eq!(press(&mut remote, &view, Control::A), no);
    press(&mut remote, &view, Control::B);
    assert!(!remote.open);
}
