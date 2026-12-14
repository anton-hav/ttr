use std::path::Path;

use super::*;

fn app(dir: &Path) -> (App, mpsc::Receiver<AppEvent>) {
    let (tx, rx) = mpsc::channel();
    let place = Place::with_dirs(dir.join("config"), dir.join("data")).unwrap();
    let app = App::new(Settings::default(), place, dir.to_owned(), tx, None);
    (app, rx)
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn ctrl(app: &mut App, c: char) {
    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn command(app: &mut App, text: &str) {
    press(app, KeyCode::Char(':'));
    typed(app, text);
    press(app, KeyCode::Enter);
}

/// Handles events until the task ends.
fn wait_for_end(app: &mut App, rx: &mpsc::Receiver<AppEvent>, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (c, t) = app.model.find_task(name).unwrap();
        if !app.model.collections[c].tasks[t].status.is_running() {
            return;
        }
        assert!(Instant::now() < deadline, "the task didn't end");
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) {
            app.on_event(event);
        }
    }
}

fn task<'a>(app: &'a App, name: &str) -> &'a Task {
    let (c, t) = app.model.find_task(name).unwrap();
    &app.model.collections[c].tasks[t]
}

fn lines(task: &Task) -> Vec<String> {
    (task.output.first()..task.output.end())
        .filter_map(|i| task.output.get(i))
        .map(ttr_ui::ansi::strip)
        .collect()
}

/// Whether scripts go to cmd: on Windows.
fn cmd() -> bool {
    ttr_core::is_cmd(&ttr_core::Settings::default().shell())
}

/// A variable in a script: as sh writes it, which ttr turns into cmd's.
fn var(name: &str) -> String {
    format!("${name}")
}

/// The command that prints the current folder.
fn pwd() -> &'static str {
    if cmd() { "cd" } else { "pwd" }
}

fn scripts_of_tabs(app: &App) -> Vec<String> {
    app.tabs.iter().map(|t| t.script.clone()).collect()
}

fn values(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn env(line: &str) -> BTreeMap<String, String> {
    ttr_core::collections::parse_env(line).unwrap()
}

/// A collection, saved as the form would.
fn collection(app: &mut App, name: &str, dir: &str, vars: &str) {
    app.on_form_saved(values(&[name, dir, ""]), env(vars), &FormFor::NewCollection).unwrap();
}

/// An item, saved as the form would.
fn item(app: &mut App, collection: &str, script: &str, name: &str, dir: &str, vars: &str) {
    let purpose = FormFor::NewItem(collection.to_owned());
    app.on_form_saved(values(&[script, name, dir, ""]), env(vars), &purpose).unwrap();
}

fn run(app: &mut App, rx: &mpsc::Receiver<AppEvent>, name: &str) {
    command(app, &format!("run {name}"));
    wait_for_end(app, rx, name);
}

#[test]
fn makes_a_script_in_the_files_and_adds_it_through_the_form() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    app.focus = Pane::Files;
    press(&mut app, KeyCode::Char('a'));
    typed(&mut app, "web/hello");
    press(&mut app, KeyCode::Enter);
    // The new script opens in the editor.
    assert_eq!(app.editing.as_ref().unwrap().script, "web/hello.sh");
    typed(&mut app, "iecho hello");
    press(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'h');
    press(&mut app, KeyCode::Char('A'));
    typed(&mut app, "site");
    ctrl(&mut app, 's');
    assert_eq!(app.model.collections[0].name(), "site");
    // a: the script field completes.
    press(&mut app, KeyCode::Char('a'));
    typed(&mut app, "hel");
    press(&mut app, KeyCode::Tab);
    ctrl(&mut app, 's');
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.model.collections[0].tasks[0].def.script, "web/hello.sh");
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].items[0].script, "web/hello.sh");
    run(&mut app, &rx, "site/hello");
    assert!(lines(task(&app, "hello")).contains(&"hello".to_owned()));
}

#[test]
fn the_item_overrides_the_collection_which_overrides_the_script() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("proj/web")).unwrap();
    let (mut app, rx) = app(dir.path());
    let text =
        format!("# env: A=s\n# env: Z=s\necho {} {} {}\n{}\n", var("A"), var("B"), var("Z"), pwd());
    app.scripts.write("show.sh", &text).unwrap();
    collection(&mut app, "c", "proj", "A=c; B=c");
    item(&mut app, "c", "show", "", "web", "B=i");
    item(&mut app, "c", "show", "plain", "", "");
    run(&mut app, &rx, "c/show");
    let out = lines(task(&app, "c/show"));
    assert_eq!(out[1], "c i s");
    assert!(out[2].ends_with("proj/web") || out[2].ends_with("proj\\web"), "{out:?}");
    run(&mut app, &rx, "c/plain");
    let out = lines(task(&app, "c/plain"));
    assert_eq!(out[1], "c c s");
    assert!(out[2].ends_with("proj"), "{out:?}");
}

#[test]
fn forms_refuse_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    collection(&mut app, "web", "", "");
    let again = app.on_form_saved(values(&["web", "", ""]), env(""), &FormFor::NewCollection);
    assert_eq!(again.unwrap_err().0, 0);
    item(&mut app, "web", "dev", "", "", "");
    // The same name twice needs a name of its own; the missing script was made.
    let twice =
        app.on_form_saved(values(&["dev", "", "", ""]), env(""), &FormFor::NewItem("web".into()));
    assert_eq!(twice.unwrap_err().0, 1);
    assert!(app.scripts.exists("dev.sh"));
    item(&mut app, "web", "dev", "dev 2", "", "PORT=2");
    assert_eq!(app.model.task_names(), ["web/dev", "web/dev 2"]);
}

#[cfg(unix)]
#[test]
fn includes_run_first_in_the_same_shell_with_their_own_status() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    app.scripts.write("common/setup.sh", "GREETING=hi\necho setting up\n").unwrap();
    app.scripts
        .write("main.sh", "# include: common/setup\necho \"$GREETING from main\"\n")
        .unwrap();
    app.scripts.write("bad.sh", "echo trying\nreturn 3\n").unwrap();
    app.scripts.write("uses-bad.sh", "# include: bad\necho never\n").unwrap();
    collection(&mut app, "c", "", "");
    item(&mut app, "c", "main", "", "", "");
    item(&mut app, "c", "uses-bad", "", "", "");
    run(&mut app, &rx, "c/main");
    let main = task(&app, "c/main");
    let out = lines(main);
    assert!(out.contains(&"── common/setup.sh ──".to_owned()), "{out:?}");
    assert!(out.contains(&"hi from main".to_owned()), "{out:?}");
    assert!(matches!(main.parts[0].status, PartStatus::Done { .. }));
    assert!(matches!(main.parts[1].status, PartStatus::Done { .. }));
    assert!(matches!(main.status, Status::Done { .. }));

    run(&mut app, &rx, "c/uses-bad");
    let failed = task(&app, "c/uses-bad");
    assert!(matches!(failed.status, Status::Failed { exit: Some(Exit::Code(3)), .. }));
    assert!(matches!(failed.parts[0].status, PartStatus::Failed { code: Some(3), .. }));
    assert_eq!(failed.parts[1].status, PartStatus::Skipped);
    assert!(!lines(failed).contains(&"never".to_owned()));
}

#[test]
fn the_editor_completes_includes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("common/setup.sh", "true\n").unwrap();
    app.scripts.write("main.sh", "echo main\n").unwrap();
    command(&mut app, "edit main");
    typed(&mut app, "O# include: setu");
    let completion = app.editing.as_ref().unwrap().completion.as_ref().unwrap();
    assert_eq!(completion.chosen(), "common/setup.sh");
    assert_eq!(completion.found.items[0].detail, "true");
    assert_eq!(completion.ghost(), "");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    ctrl(&mut app, 's');
    assert_eq!(app.scripts.read("main.sh").unwrap(), "# include: common/setup.sh\necho main\n");
    assert!(app.editing.as_ref().unwrap().completion.is_none());
}

#[test]
fn renaming_a_script_carries_its_items_and_deleting_leaves_them_missing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("web/dev.sh", "true\n").unwrap();
    collection(&mut app, "c", "", "");
    item(&mut app, "c", "web/dev", "", "", "");
    app.rename_script("web/dev.sh", "serve");
    let def = &app.model.collections[0].tasks[0].def;
    assert_eq!((def.script.as_str(), def.name()), ("web/serve.sh", "dev"));
    app.rename_script("web", "site");
    assert_eq!(app.model.collections[0].tasks[0].def.script, "site/serve.sh");
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].items[0].script, "site/serve.sh");
    app.delete_script("site/serve.sh");
    assert!(app.model.collections[0].tasks[0].missing);
}

#[test]
fn renaming_a_script_rewrites_the_includes_of_others() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("common/setup.sh", "true\n").unwrap();
    app.scripts.write("a.sh", "# include: common/setup\necho a\n").unwrap();
    app.scripts.write("b.sh", "# include: common/setup.sh\necho b\n").unwrap();
    command(&mut app, "edit b");
    app.rename_script("common/setup.sh", "prepare");
    assert_eq!(app.scripts.read("a.sh").unwrap(), "# include: common/prepare\necho a\n");
    // The open editor shows the new text, saved.
    let editing = app.editing.as_ref().unwrap();
    assert_eq!(editing.editor.text(), "# include: common/prepare.sh\necho b\n");
    assert!(!editing.modified());
    assert!(app.message.as_ref().unwrap().text.contains("2 scripts"));
    app.rename_script("common", "lib");
    assert_eq!(app.scripts.read("a.sh").unwrap(), "# include: lib/prepare\necho a\n");
    assert_eq!(taskfile::parts(&app.scripts, "b.sh").unwrap().len(), 2);
}

#[test]
fn variables_are_edited_in_their_own_window_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    let text = format!("# env: A=script\necho {} {} {}\n", var("A"), var("B"), var("C"));
    app.scripts.write("show.sh", &text).unwrap();
    collection(&mut app, "c", "", "B=collection");
    item(&mut app, "c", "show", "", "", "");
    press(&mut app, KeyCode::Char('v'));
    assert!(matches!(app.mode, Mode::Env(..)), "no variables window");
    app.on_paste("export C=pasted\nA='item'\n");
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Normal));
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].items[0].env, env("A=item; C=pasted"));
    run(&mut app, &rx, "c/show");
    assert_eq!(lines(task(&app, "c/show"))[1], "item collection pasted");
}

#[test]
fn enter_opens_the_script_and_e_the_parameters() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    collection(&mut app, "web", "", "");
    item(&mut app, "web", "dev", "", "", "");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.editing.as_ref().unwrap().script, "dev.sh");
    assert_eq!(app.focus, Pane::Editor);
    ctrl(&mut app, 'h');
    press(&mut app, KeyCode::Char('e'));
    assert!(matches!(app.mode, Mode::Form(_, FormFor::Item(..))));
    press(&mut app, KeyCode::Esc);
    app.select(&Key::Collection("web".into()));
    press(&mut app, KeyCode::Char('e'));
    assert!(matches!(app.mode, Mode::Form(_, FormFor::Collection(_))));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Enter);
    assert!(!app.model.collections[0].open);
}

#[test]
fn selects_a_block_and_saves_it_as_a_script() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("main.sh", "# env: A=1\n\nnpm ci\nnpm run build\n\nnpm start\n").unwrap();
    command(&mut app, "edit main");
    typed(&mut app, "jjj");
    typed(&mut app, " sv");
    assert_eq!(app.editing.as_ref().unwrap().editor.mode(), EditorMode::Visual);
    typed(&mut app, " ss");
    typed(&mut app, "steps/build");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.scripts.read("steps/build.sh").unwrap(), "npm ci\nnpm run build\n");
    assert_eq!(app.files.selected().unwrap().path, "steps/build.sh");
    // Without a selection, the block under the cursor; an existing script needs the !.
    typed(&mut app, "G");
    command(&mut app, "saveas steps/build");
    assert!(app.message.as_ref().unwrap().text.contains("saveas!"));
    command(&mut app, "saveas! steps/build");
    assert_eq!(app.scripts.read("steps/build.sh").unwrap(), "npm start\n");
}

#[test]
fn ctrl_z_undoes_even_after_the_autosave_and_revert_goes_back_to_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("main.sh", "echo one\n").unwrap();
    command(&mut app, "edit main");
    typed(&mut app, "A two");
    ctrl(&mut app, 'z');
    let editing = app.editing.as_ref().unwrap();
    assert_eq!(editing.editor.mode(), EditorMode::Normal);
    assert_eq!(editing.editor.text(), "echo one\n");
    ctrl(&mut app, 'y');
    typed(&mut app, "0Cecho three");
    press(&mut app, KeyCode::Esc);
    ctrl(&mut app, 's');
    assert_eq!(app.scripts.read("main.sh").unwrap(), "echo three\n");
    command(&mut app, "revert");
    app.editing.as_mut().unwrap().changed = Some(Instant::now() - AUTOSAVE);
    app.on_tick();
    assert_eq!(app.scripts.read("main.sh").unwrap(), "echo one\n");
    ctrl(&mut app, 'y');
    assert_eq!(app.editing.as_ref().unwrap().editor.text(), "echo one two\n");
}

#[test]
fn the_editor_completes_commands_in_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    std::fs::write(dir.path().join("package.json"), r#"{"scripts": {"dev": "vite"}}"#).unwrap();
    app.commands = Some(vec!["npm".into(), "node".into()]);
    app.scripts.write("main.sh", "").unwrap();
    command(&mut app, "edit main");
    typed(&mut app, "inp");
    assert_eq!(app.editing.as_ref().unwrap().completion.as_ref().unwrap().ghost(), "m");
    press(&mut app, KeyCode::Tab);
    typed(&mut app, " run d");
    assert_eq!(app.editing.as_ref().unwrap().completion.as_ref().unwrap().ghost(), "ev");
    press(&mut app, KeyCode::Right);
    typed(&mut app, " $HO");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    ctrl(&mut app, 's');
    // The first variable starting with HO: HOME on Unix, HOMEDRIVE on Windows.
    let text = app.scripts.read("main.sh").unwrap();
    assert!(text.starts_with("npm run dev $HOME"), "{text}");
}

#[test]
fn gf_opens_the_include_in_a_tab() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("common/setup.sh", "true\n").unwrap();
    app.scripts.write("main.sh", "# include: common/setup\n# include: gone\necho main\n").unwrap();
    command(&mut app, "edit main");
    typed(&mut app, "A # more");
    press(&mut app, KeyCode::Esc);
    typed(&mut app, "gf");
    assert_eq!(app.editing.as_ref().unwrap().script, "common/setup.sh");
    assert_eq!(scripts_of_tabs(&app), ["main.sh", "common/setup.sh"]);
    // The tab that went to the back was saved.
    assert_eq!(
        app.scripts.read("main.sh").unwrap(),
        "# include: common/setup # more\n# include: gone\necho main\n"
    );
    typed(&mut app, "gT");
    assert_eq!(app.editing.as_ref().unwrap().script, "main.sh");
    typed(&mut app, "jgf");
    assert!(app.message.as_ref().unwrap().text.contains("no script gone.sh"));
    typed(&mut app, "jgf");
    assert!(app.message.as_ref().unwrap().text.contains("# include: line"));
    typed(&mut app, "gt");
    assert_eq!(app.editing.as_ref().unwrap().script, "common/setup.sh");
    // Renaming follows the tabs; deleting the front script brings the other to the front.
    app.rename_script("common", "lib");
    assert_eq!(scripts_of_tabs(&app), ["main.sh", "lib/setup.sh"]);
    app.delete_script("lib/setup.sh");
    assert_eq!(scripts_of_tabs(&app), ["main.sh"]);
    assert_eq!(app.editing.as_ref().unwrap().script, "main.sh");
    command(&mut app, "close");
    assert!(app.editing.is_none() && app.tabs.is_empty());
    assert_eq!(app.focus, Pane::Tasks);
}

#[test]
fn blocks_are_lines_between_empty_ones() {
    let text = "a\nb\n\nc\n";
    assert_eq!(block_at(text, 0), Some((0, 3)));
    assert_eq!(block_at(text, 2), Some((0, 3)));
    assert_eq!(block_at(text, 4), None);
    assert_eq!(block_at(text, 5), Some((5, 6)));
    assert_eq!(block_at("", 0), None);
}

#[test]
fn sees_changes_made_outside() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("a.sh", "true\n").unwrap();
    let text = "[[collection]]\nname = \"ops\"\n\n[[collection.item]]\nscript = \"a.sh\"\n";
    std::fs::create_dir_all(&app.place.dir).unwrap();
    std::fs::write(app.place.collections_file(), text).unwrap();
    app.collections_time = None;
    app.last_scan = Instant::now() - RESCAN;
    app.on_tick();
    assert_eq!(app.model.find_task("ops/a"), Ok((0, 0)));
    assert_eq!(app.files.visible().len(), 1);
}

#[test]
fn moves_the_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    collection(&mut app, "web", "", "");
    item(&mut app, "web", "x", "", "", "");
    command(&mut app, "datadir");
    assert!(app.message.as_ref().unwrap().text.contains("the default"));
    let to = dir.path().join("moved");
    command(&mut app, &format!("datadir {}", to.display()));
    assert!(to.join("scripts/x.sh").exists());
    assert!(to.join("collections.toml").exists());
    assert_eq!(app.model.find_task("web/x"), Ok((0, 0)));
}

#[test]
fn stops_and_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    let long =
        if cmd() { "echo started\nping -n 30 127.0.0.1\n" } else { "echo started; sleep 30\n" };
    app.scripts.write("long.sh", long).unwrap();
    collection(&mut app, "web", "", "");
    item(&mut app, "web", "long", "", "", "");
    command(&mut app, "run web/long");
    let run = task(&app, "long").run;
    command(&mut app, "run long");
    assert_eq!(task(&app, "long").run, run);
    command(&mut app, "restart");
    let deadline = Instant::now() + Duration::from_secs(20);
    while task(&app, "long").run == run {
        assert!(Instant::now() < deadline, "it didn't run again");
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) {
            app.on_event(event);
        }
    }
    press(&mut app, KeyCode::Char('s'));
    wait_for_end(&mut app, &rx, "long");
    assert!(matches!(task(&app, "long").status, Status::Stopped { .. }));
}

#[test]
fn deletes_from_the_collection_after_asking_and_keeps_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    collection(&mut app, "web", "", "");
    item(&mut app, "web", "one", "", "", "");
    item(&mut app, "web", "two", "", "", "");
    press(&mut app, KeyCode::Char('K'));
    assert_eq!(app.model.collections[0].tasks[0].name(), "two");
    press(&mut app, KeyCode::Char('D'));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.model.collections[0].tasks.len(), 2);
    press(&mut app, KeyCode::Char('D'));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.model.task_names(), ["web/one"]);
    assert!(app.scripts.exists("two.sh"));
}

#[test]
fn leader_keys_run_commands() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    typed(&mut app, " ca");
    assert!(matches!(app.mode, Mode::Command(_)));
    typed(&mut app, "api");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Form(..)));
    ctrl(&mut app, 's');
    assert_eq!(app.model.collections[0].name(), "api");
    typed(&mut app, " ?");
    assert!(matches!(app.mode, Mode::Help(_)));
}

#[test]
fn highlights_the_header() {
    let spans = highlight("# include: a\n# note\necho\n# env: B=1\n");
    assert_eq!(spans[0], (0, 12, Style::new().fg(Color::Cyan)));
    assert_eq!(spans[1].2, Style::new().fg(Color::DarkGray));
    // After the first command, settings are only comments.
    assert_eq!(spans[2].2, Style::new().fg(Color::DarkGray));
}

#[test]
fn quits_at_once_with_nothing_running() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    command(&mut app, "q");
    assert!(app.quit);
}

#[test]
fn one_script_in_two_collections_keeps_two_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    app.scripts.write("show.sh", &format!("echo {}\n", var("WHO"))).unwrap();
    collection(&mut app, "a", "", "WHO=first");
    collection(&mut app, "b", "", "WHO=second");
    item(&mut app, "a", "show", "", "", "");
    item(&mut app, "b", "show", "", "", "");
    run(&mut app, &rx, "a/show");
    run(&mut app, &rx, "b/show");
    assert_eq!(lines(task(&app, "a/show"))[1], "first");
    assert_eq!(lines(task(&app, "b/show"))[1], "second");
}

#[test]
fn a_tab_per_task_with_its_own_output_and_one_text() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    app.scripts.write("show.sh", &format!("echo {}\n", var("WHO"))).unwrap();
    collection(&mut app, "a", "", "WHO=first");
    collection(&mut app, "b", "", "WHO=second");
    item(&mut app, "a", "show", "", "", "");
    item(&mut app, "b", "show", "", "", "");
    app.select(&Key::Task("a".into(), "show".into()));
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'h');
    app.select(&Key::Task("b".into(), "show".into()));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.shown(), app.model.find("b", "show"));
    // Space r in the editor runs the tab's task.
    typed(&mut app, " r");
    wait_for_end(&mut app, &rx, "b/show");
    assert_eq!(lines(task(&app, "b/show"))[1], "second");
    assert!(task(&app, "a/show").output.is_empty());
    // The other tab: its own task and output, the same text.
    typed(&mut app, "gT");
    assert_eq!(app.shown(), app.model.find("a", "show"));
    typed(&mut app, "A # edited");
    press(&mut app, KeyCode::Esc);
    typed(&mut app, "gt");
    let edited = format!("echo {} # edited\n", var("WHO"));
    assert_eq!(app.editing.as_ref().unwrap().editor.text(), edited);
    // Enter on the same task again brings its tab back rather than a new one.
    ctrl(&mut app, 'h');
    app.select(&Key::Task("a".into(), "show".into()));
    press(&mut app, KeyCode::Enter);
    assert_eq!((app.tabs.len(), app.active_tab), (2, 0));
    // Closing one keeps the text for the other.
    command(&mut app, "close");
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.shown(), app.model.find("b", "show"));
}

#[cfg(unix)]
#[test]
fn editing_a_script_that_runs_elsewhere_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, rx) = app(dir.path());
    app.scripts.write("long.sh", "sleep 30\n").unwrap();
    collection(&mut app, "a", "", "");
    collection(&mut app, "b", "", "");
    item(&mut app, "a", "long", "", "", "");
    item(&mut app, "b", "long", "", "", "");
    command(&mut app, "run a/long");
    app.select(&Key::Task("b".into(), "long".into()));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(app.mode, Mode::Confirm(ConfirmFor::EditRunning(..))));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.editing.as_ref().unwrap().editor.text(), "sleep 30\n");
    // Moving is fine; an edit asks, and a yes lets it through, and the next ones too.
    typed(&mut app, "w");
    assert!(matches!(app.mode, Mode::Normal));
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.editing.as_ref().unwrap().editor.text(), "sleep 0\n");
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.editing.as_ref().unwrap().editor.text(), "sleep \n");
    command(&mut app, "stopall");
    wait_for_end(&mut app, &rx, "a/long");
}

fn draw(app: &App) {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
}

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    let event = MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
    app.on_mouse(event);
}

#[test]
fn ctrl_w_and_commands_size_the_windows_and_keep_the_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    draw(&app);
    let left = app.areas.get().left.width;
    // A count first, as in nvim.
    ctrl(&mut app, 'w');
    assert!(matches!(app.mode, Mode::Window(None)));
    typed(&mut app, "5>");
    draw(&app);
    assert_eq!(app.areas.get().left.width, left + 5);
    // From a right window, > widens the right one.
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'w');
    typed(&mut app, ">");
    draw(&app);
    assert_eq!(app.areas.get().left.width, left + 4);
    ctrl(&mut app, 'h');
    command(&mut app, "resize 10");
    draw(&app);
    assert_eq!(app.areas.get().tasks.height, 10);
    ctrl(&mut app, 'w');
    typed(&mut app, "3+");
    draw(&app);
    assert_eq!(app.areas.get().tasks.height, 13);
    command(&mut app, "vertical resize 50");
    draw(&app);
    assert_eq!(app.areas.get().left.width, 50);
    // Kept for the next run.
    app.save_layout();
    let (again, _rx) = self::app(dir.path());
    draw(&again);
    assert_eq!(again.areas.get().left.width, 50);
    assert_eq!(again.areas.get().tasks.height, 13);
    command(&mut app, "equal");
    draw(&app);
    assert_eq!(app.areas.get().left.width, 40);
}

#[test]
fn the_mouse_drags_the_borders() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    draw(&app);
    let border = app.areas.get().left.right() - 1;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), border, 5);
    assert_eq!(app.dragging, Some(Divider::Columns));
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 60, 5);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 60, 5);
    draw(&app);
    assert_eq!(app.areas.get().left.width, 61);
    assert!(dir.path().join("data/layout.toml").exists());
    let between = app.areas.get().tasks.bottom() - 1;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 3, between);
    assert_eq!(app.dragging, Some(Divider::Left));
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 3, 9);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 3, 9);
    draw(&app);
    assert_eq!(app.areas.get().tasks.height, 10);
    // A click inside a window still only focuses it.
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 80, 10);
    assert_eq!(app.focus, Pane::Output);
    assert_eq!(app.dragging, None);
}

/// The keys the leader's popup shows at this path.
fn leader_keys(app: &App, path: &[char]) -> String {
    crate::keymap::group_at(path)
        .unwrap()
        .iter()
        .filter(|b| app.binding_available(b))
        .map(|b| b.key)
        .collect()
}

#[test]
fn the_leader_shows_only_what_works_here() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    // Nothing yet: no running, no editor, no tasks.
    let keys = leader_keys(&app, &[]);
    for key in ['r', 'x', 'S', 'R', 'e', 'v', 't', 's', 'f', 'F'] {
        assert!(!keys.contains(key), "{key} in {keys}");
    }
    assert!(keys.contains('c') && keys.contains('n') && keys.contains('q'), "{keys}");
    // Space r on nothing does nothing.
    typed(&mut app, " r");
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.message.is_none());

    // A script in no collection, open in the editor: nothing runs it.
    app.scripts.write("lone.sh", "# include: other\ntrue\n").unwrap();
    app.scripts.write("other.sh", "true\n").unwrap();
    command(&mut app, "edit lone");
    let keys = leader_keys(&app, &[]);
    assert!(!keys.contains('r'), "{keys}");
    assert!(keys.contains('s'), "{keys}");
    assert_eq!(leader_keys(&app, &['s']), "vswugc");
    typed(&mut app, "j");
    assert_eq!(leader_keys(&app, &['s']), "vswuc");
    // The task window's things aren't the editor's: no parameters without the tab's task.
    assert!(!keys.contains('e') && !keys.contains('t'), "{keys}");
    // In a collection, it runs; from its tab, e and v are that task's.
    collection(&mut app, "c", "", "");
    item(&mut app, "c", "lone", "", "", "");
    app.focus = Pane::Editor;
    assert!(leader_keys(&app, &[]).contains('r'));
    app.focus = Pane::Tasks;
    app.select(&Key::Task("c".into(), "lone".into()));
    press(&mut app, KeyCode::Enter);
    let keys = leader_keys(&app, &[]);
    assert!(keys.contains('e') && keys.contains('v'), "{keys}");
    typed(&mut app, " e");
    assert!(matches!(app.mode, Mode::Form(_, FormFor::Item(..))));
    press(&mut app, KeyCode::Esc);
    assert!(!app.cmdline_context().hidden.contains(&"run"));
    assert!(app.cmdline_context().hidden.contains(&"stopall"));
}

/// The status line as drawn.
fn status_line(app: &App) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..120).map(|x| buffer[(x, 19)].symbol().to_owned()).collect()
}

#[test]
fn the_status_line_shows_the_editor_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    app.scripts.write("a.sh", "echo a\n").unwrap();
    assert!(status_line(&app).starts_with(" NORMAL "));
    command(&mut app, "edit a");
    assert!(status_line(&app).starts_with(" NORMAL "));
    typed(&mut app, "i");
    assert!(status_line(&app).starts_with(" INSERT "));
    press(&mut app, KeyCode::Esc);
    typed(&mut app, "V");
    assert!(status_line(&app).starts_with(" V-LINE "));
    press(&mut app, KeyCode::Esc);
    typed(&mut app, "i");
    // Another window is viewing, whatever the editor was in.
    ctrl(&mut app, 's');
    app.focus = Pane::Tasks;
    assert!(status_line(&app).starts_with(" NORMAL "));
}

/// An app with a task that printed `text`, its output in focus.
fn with_output(dir: &Path, text: &str) -> App {
    let (mut app, rx) = app(dir);
    app.scripts.write("say.sh", text).unwrap();
    collection(&mut app, "c", "", "");
    item(&mut app, "c", "say", "", "", "");
    run(&mut app, &rx, "c/say");
    app.select(&Key::Task("c".into(), "say".into()));
    app.focus = Pane::Output;
    draw(&app);
    app
}

#[test]
fn the_output_has_a_cursor_and_copies_what_is_selected() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_output(dir.path(), "echo alpha beta\necho gamma\necho delta\n");
    // Lines: the command, alpha beta, gamma, delta, the exit note; the cursor starts at the end.
    let at = |app: &App| task(app, "c/say").cursor;
    typed(&mut app, "gj");
    assert_eq!(at(&app), Some((1, 0)));
    assert!(task(&app, "c/say").top.is_some(), "moving stops following");
    typed(&mut app, "w");
    assert_eq!(at(&app), Some((1, 6)));
    typed(&mut app, "ve");
    // e is the parameters; the selection goes on with l.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    typed(&mut app, "vlll");
    typed(&mut app, "y");
    assert_eq!(app.copied.as_deref(), Some("beta"));
    assert!(task(&app, "c/say").selection.is_none());
    typed(&mut app, "Vjy");
    assert_eq!(app.copied.as_deref(), Some("alpha beta\ngamma"));
    // A block: columns 1 to 2 of three lines.
    typed(&mut app, "gj0l");
    app.on_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL));
    typed(&mut app, "ljjy");
    assert_eq!(app.copied.as_deref(), Some("lp\nam\nel"));
    // No selection: the line under the cursor; Y: all of it.
    typed(&mut app, "y");
    assert_eq!(app.copied.as_deref(), Some("delta"));
    typed(&mut app, "Y");
    let all = app.copied.clone().unwrap();
    assert!(all.starts_with("$ echo") && all.contains("gamma") && all.contains("exit 0"), "{all}");
    ctrl(&mut app, 'a');
    typed(&mut app, "y");
    assert_eq!(app.copied.as_deref(), Some(all.as_str()));
    // G follows the end again.
    typed(&mut app, "G");
    assert_eq!((task(&app, "c/say").top, at(&app)), (None, None));
}

#[test]
fn the_search_puts_the_cursor_on_the_match() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_output(dir.path(), "echo one\necho two Needle\necho three\n");
    command(&mut app, "search needle");
    assert_eq!(task(&app, "c/say").cursor, Some((2, 4)));
}

#[test]
fn the_mouse_puts_the_cursor_and_selects() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_output(dir.path(), "echo first\necho second\n");
    let inner = app.output_rows.borrow().0;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), inner.x + 1, inner.y + 1);
    assert_eq!(task(&app, "c/say").cursor, Some((1, 1)));
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), inner.x + 2, inner.y + 2);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), inner.x + 2, inner.y + 2);
    typed(&mut app, "y");
    assert_eq!(app.copied.as_deref(), Some("irst\nsec"));
}

#[test]
fn duplicates_tasks_collections_and_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _rx) = app(dir.path());
    collection(&mut app, "web", "proj", "A=1");
    item(&mut app, "web", "dev", "", "front", "PORT=1");
    item(&mut app, "web", "build", "", "", "");
    app.focus = Pane::Tasks;
    app.select(&Key::Task("web".into(), "dev".into()));
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Char('y'));
    // A copy goes right after what is copied, and is selected: the second y copies it.
    assert_eq!(app.model.task_names(), ["web/dev", "web/dev 2", "web/dev 3", "web/build"]);
    assert_eq!(app.selected_key(), Some(Key::Task("web".into(), "dev 3".into())));
    let copy = &task(&app, "web/dev 2").def;
    assert_eq!((copy.script.as_str(), copy.dir.as_str()), ("dev.sh", "front"));
    assert_eq!(copy.env["PORT"], "1");
    // Saved.
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].items.len(), 4);
    // A collection, with its tasks.
    app.select(&Key::Collection("web".into()));
    command(&mut app, "duplicate");
    let names: Vec<&str> = app.model.collections.iter().map(|c| c.name()).collect();
    assert_eq!(names, ["web", "web 2"]);
    assert_eq!(app.model.collections[1].def.env["A"], "1");
    assert_eq!(app.model.collections[1].tasks.len(), 4);
    // A script: asks for a name, keeps the text and the extension.
    app.scripts.write("lib/setup.sh", "export X=1\n").unwrap();
    app.files.scan(&app.scripts);
    app.files.select("lib/setup.sh");
    app.focus = Pane::Files;
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.scripts.read("lib/setup copy.sh").unwrap(), "export X=1\n");
    assert_eq!(app.files.selected().unwrap().path, "lib/setup copy.sh");
    // An existing name is refused.
    app.files.select("lib/setup.sh");
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.scripts.files().len(), 4, "{:?}", app.scripts.files());
    // A folder isn't copied.
    app.files.select("lib");
    assert!(!app.available("duplicate"));
}

#[test]
fn package_json_scripts_chosen_for_a_collection_are_its_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    let package = |scripts: &str| {
        std::fs::write(web.join("package.json"), format!(r#"{{"scripts": {{{scripts}}}}}"#))
            .unwrap();
    };
    package(r#""dev": "echo dev", "build": "echo build", "test": "echo test""#);
    let (mut app, _rx) = app(dir.path());
    app.on_form_saved(values(&["web", "web", "dev, build"]), env(""), &FormFor::NewCollection)
        .unwrap();
    item(&mut app, "web", "lint", "", "", "");
    // Items first, then the scripts in the order chosen; not saved as items.
    assert_eq!(app.model.task_names(), ["web/lint", "web/dev", "web/build"]);
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].items.len(), 1);
    assert_eq!(saved.collections[0].package, ["dev", "build"]);
    let dev = task(&app, "web/dev");
    assert_eq!(dev.text, "npm run dev\n");
    assert!(!dev.missing);
    // pnpm's lock file makes it pnpm's; a script gone from the file is missing.
    std::fs::write(web.join("pnpm-lock.yaml"), "").unwrap();
    package(r#""dev": "echo dev""#);
    app.rescan();
    assert_eq!(task(&app, "web/dev").text, "pnpm run dev\n");
    assert!(task(&app, "web/build").missing);
    // Not renamed, moved or given variables; deleting one unchooses it.
    app.focus = Pane::Tasks;
    app.select(&Key::Task("web".into(), "dev".into()));
    assert!(!app.available("rename"));
    assert!(!app.available("vars"));
    press(&mut app, KeyCode::Char('K'));
    assert_eq!(app.model.task_names(), ["web/lint", "web/dev", "web/build"]);
    // e opens the collection's form, at the package.json field.
    press(&mut app, KeyCode::Char('e'));
    assert!(matches!(app.mode, Mode::Form(_, FormFor::Collection(_))));
    app.mode = Mode::Normal;
    app.select(&Key::Task("web".into(), "build".into()));
    press(&mut app, KeyCode::Char('D'));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.model.task_names(), ["web/lint", "web/dev"]);
    let saved = Collections::load(&app.place.collections_file()).unwrap();
    assert_eq!(saved.collections[0].package, ["dev"]);
    // Not copied; a copy of the collection chooses the same.
    app.select(&Key::Task("web".into(), "dev".into()));
    assert!(!app.available("duplicate"));
    app.select(&Key::Collection("web".into()));
    command(&mut app, "duplicate");
    assert_eq!(app.model.collections[1].tasks.len(), 2);
    assert_eq!(app.model.collections[1].tasks[1].package.as_deref(), Some("dev"));
    app.select(&Key::Collection("web".into()));
    // A script named as an item is told apart.
    item(&mut app, "web", "dev.sh", "", "", "");
    let names = app.model.task_names();
    assert!(names.contains(&"web/dev (package.json)".to_owned()), "{names:?}");
}

#[test]
fn a_package_json_script_runs_in_the_collections_folder() {
    let npm = std::process::Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" })
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success());
    if !npm {
        eprintln!("no npm here: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("package.json"), r#"{"scripts": {"hello": "echo hello from npm"}}"#)
        .unwrap();
    let (mut app, rx) = app(dir.path());
    app.on_form_saved(values(&["web", "web", "hello"]), env(""), &FormFor::NewCollection).unwrap();
    run(&mut app, &rx, "web/hello");
    let task = task(&app, "web/hello");
    assert!(matches!(task.status, Status::Done { .. }), "{:?}", lines(task));
    assert!(lines(task).iter().any(|l| l == "hello from npm"), "{:?}", lines(task));
}
