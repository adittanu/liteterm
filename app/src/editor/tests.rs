//! The Markdown of notes against what the TipTap editor made of it.

use super::{caret::*, doc::*, edit::*, parse::parse, tree::*, typing::*, write::write};
use rune::edit::{Key, Mods};
use serde::Deserialize;

/// One note as TipTap read and wrote it
#[derive(Deserialize)]
struct Golden {
    md: String,
    /// Its blocks, in the form of [`show`]
    doc: String,
    /// What it wrote; none where it changed the note by that
    out: Option<String>,
}

fn show(blocks: &Blocks) -> String {
    blocks.iter().map(|b| show_block(b)).collect::<Vec<_>>().join(" ")
}

fn show_block(b: &Block) -> String {
    let inside = if b.kind.is_text() { show_text(&b.text) } else { show(&b.kids) };
    let name = match &b.kind {
        Kind::Note => "note".into(),
        Kind::Paragraph => "p".into(),
        Kind::Heading(n) => format!("h{n}"),
        Kind::Code(info) => format!("code:{info}"),
        Kind::Quote => "quote".into(),
        Kind::Bullets { tight } => format!("ul{}", if *tight { "" } else { "~" }),
        Kind::Numbers { start, tight } => format!("ol{start}{}", if *tight { "" } else { "~" }),
        Kind::Tasks => "tasks".into(),
        Kind::Item => "li".into(),
        Kind::Task(done) => if *done { "done" } else { "todo" }.into(),
        Kind::Table => "table".into(),
        Kind::Row => "tr".into(),
        Kind::Cell { header, .. } => if *header { "th" } else { "td" }.into(),
        Kind::Rule => "hr".into(),
        Kind::Image(i) => format!("img:{}|{}|{}", i.src, i.alt, i.title),
    };
    format!("{name}({inside})")
}

fn show_text(text: &Text) -> String {
    let mut out = String::new();
    for (range, looks) in text.runs() {
        let marks = [(looks.bold, 'b'), (looks.code, 'c'), (looks.italic, 'i'), (looks.strike, 's')];
        let marks: String = marks.iter().filter(|(on, _)| *on).map(|(_, m)| m).collect();
        for (i, part) in text[range].split('\n').enumerate() {
            if i > 0 {
                out.push('/');
            }
            if !part.is_empty() {
                out.push_str(&format!("{marks}{part:?}"));
            }
        }
    }
    out
}

/// Reads and writes it, and checks that what was written stays as it is
fn round(md: &str) -> (String, String) {
    let doc = parse(md);
    let out = write(&doc);
    assert_eq!(write(&parse(&out)), out, "{md:?} settles at once");
    (show(&doc.blocks), out)
}

#[test]
fn notes_mean_what_they_meant_in_tiptap() {
    let all: Vec<Golden> = serde_json::from_str(include_str!("../../samples/notes.json")).unwrap();
    for g in &all {
        let doc = parse(&g.md);
        assert_eq!(show(&doc.blocks), g.doc, "{:?}", g.md);
        if let Some(out) = &g.out {
            assert_eq!(write(&doc), *out, "{:?}", g.md);
        }
    }
}

/// What TipTap dropped or moved when it wrote the note back
#[test]
fn nothing_is_lost_that_tiptap_lost() {
    let same = [
        "[x](http://a.b/c?d=e) y",
        "[a](b \"c\")",
        "[a **b** `c`](d)",
        "<https://x.y>",
        "<a@b.c>",
        "[![a](b)](c)",
        "[r](http://x)\n\n[r]: http://x",
        "#### four\n\n##### five\n\n###### six",
        "| a | b |\n| :--- | ---: |\n| 1 | 2 |\n",
        "```js title=x\ncode\n```",
        "~~~a`b\ncode\n~~~",
        "````\n```\ncode\n```\n````",
        "```\n\n\n```",
        "- # h",
        "- > q",
        "- [ ] ",
        "- [ ] a\n\n- [ ] ",
        "a   b",
        "a\tb",
        "&#32;   indented",
    ];
    for md in same {
        assert_eq!(round(md).1, md);
    }
    // Two lists in a row stay two
    assert_eq!(round("- a\n\n* b"), ("ul(li(p(\"a\"))) ul(li(p(\"b\")))".into(), "- a\n\n\n* b".into()));
    assert_eq!(round("1) a\n\n1. b").1, "1. a\n\n\n1) b");
    // A heading right after a picture is still one
    assert_eq!(round("![x](a.png)\n\n# H").1, "![x](a.png)\n\n# H");
    // One look over others that end inside it
    assert_eq!(round("~~*a.b* **$HOME** ls C:~~ ...").1, "~~*a.b* **$HOME** ls C:~~ ...");
}

/// Text as typed or pasted, which holds signs that mean something in Markdown
#[test]
fn text_is_read_back_as_it_was() {
    let lines = [
        "# no heading", "#", "1. no list", "12) no list", "1.", "- no list", "-", "+ no list", "* no list", "---", "===",
        "> no quote", "```", "~~~", "    ls -la", "\tls", "  two", "[ ] no task", "[x]: http://y", "a | b", "|---|---|",
        "C:\\Users\\me\\.ssh\\config", "\\\\server\\share", "grep '\\.log$'", "__init__.py", "snake_case", "2*3*4", "`a` ``b``",
        "&amp; &lt;b&gt; &#35;", "<b>x</b>", "<!-- x -->", "http://x.y/a_b_c?d=e&f", "![a](b)", "[a](b)", "!", "a\\", "~~a~~", "~", "***", "_",
        "if [ -f \"$x\" ]; then", "echo $((1 + 2)) | sed 's/#.*//'", "日本語 **x** é",
    ];
    let check = |kind: Kind, text: &str| {
        let doc = Doc { blocks: vec![Block::text(kind.clone(), text.into())], refs: vec![] };
        let out = write(&doc);
        let back = parse(&out);
        assert!(back.refs.is_empty(), "{text:?} became {out:?}");
        assert_eq!(show(&back.blocks), show(&doc.blocks), "{text:?} became {out:?}");
    };
    for a in lines {
        check(Kind::Paragraph, a);
        check(Kind::Heading(2), a.trim_start());
        check(Kind::Code(String::new()), a);
        for b in lines {
            check(Kind::Paragraph, &format!("{a}\n{b}"));
            check(Kind::Code("sh".into()), &format!("{a}\n{b}"));
        }
    }
}

/// Whatever is in a note, reading it ends, and what is written of it is read
/// back as the same words
#[test]
fn any_text_survives() {
    const PARTS: &[&str] = &[
        " ", "a", "b1", "é", "日", "😀", "\n", "\n\n", "*", "**", "_", "__", "`", "``", "~~", "\\", "<", ">", "&amp;", "#", "# ", "- ", "+ ",
        "1. ", "2) ", "> ", "---", "===", "|", "!", "[", "]", "(", ")", "[x]", "[ ] ", "[a]: b", "\n  ", "\n    ", "\n- ", "\n> ", "\n```\n",
        "  \n", "\\\n", "| a | b |\n|---|---|\n| c", "\"", ":", "/", "\t", "<http://a.b>", "](c)", "![d](e)",
    ];
    let words = |b: &Blocks| show(b).chars().filter(|c| c.is_alphanumeric() && !c.is_ascii()).collect::<String>();
    let mut seed = 7u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    for _ in 0..4000 {
        let md: String = (0..next(24) + 1).map(|_| PARTS[next(PARTS.len())]).collect();
        let doc = parse(&md);
        let out = write(&doc);
        assert_eq!(words(&parse(&out).blocks), words(&doc.blocks), "{md:?} became {out:?}");
    }
}

/// What was done in the TipTap editor and what came of it
#[derive(Deserialize)]
struct Edited {
    md: String,
    ops: Vec<serde_json::Value>,
    doc: String,
    out: String,
    sel: String,
}

fn show_sel(sel: Sel) -> String {
    let range = |a: usize, b: usize| if a == b { a.to_string() } else { format!("{a}..{b}") };
    match sel {
        Sel::Text { anchor, head } => range(anchor, head),
        Sel::Block(pos) => format!("block {pos}"),
        Sel::Gap(pos) => format!("gap {pos}"),
        Sel::Cells { anchor, head } => format!("cells {anchor}..{head}"),
        Sel::All => "all".into(),
    }
}

/// Where text is: in the block that has it, or in the n-th one
fn find(draft: &Draft, spot: &serde_json::Value) -> usize {
    let (what, k) = (&spot[0], spot[1].as_u64().unwrap() as usize);
    let (mut n, mut found) = (0, None);
    visit(&draft.root, 0, draft.root.inner(), &mut |b, pos| {
        if b.kind.is_text() && found.is_none() {
            found = match what.as_str() {
                Some(text) => b.text.find(text).map(|i| pos + 1 + i + k),
                None => (Some(n) == what.as_u64()).then_some(pos + 1 + k),
            };
            n += 1;
        }
        true
    });
    found.unwrap()
}

fn command(tr: &mut Tr, name: &str, arg: &serde_json::Value) -> bool {
    match name {
        "toggleBulletList" => tr.toggle_list(&Kind::Bullets { tight: true }),
        "toggleOrderedList" => tr.toggle_list(&Kind::Numbers { start: 1, tight: true }),
        "toggleTaskList" => tr.toggle_list(&Kind::Tasks),
        "toggleHeading" => tr.toggle_block(&Kind::Heading(arg["level"].as_u64().unwrap() as u8)),
        "toggleCodeBlock" => tr.toggle_block(&Kind::Code(String::new())),
        "toggleBlockquote" => tr.toggle_quote(),
        "toggleBold" => tr.toggle_look(Look::Bold),
        "toggleItalic" => tr.toggle_look(Look::Italic),
        "toggleCode" => tr.toggle_look(Look::Code),
        "insertTable" => {
            tr.insert_table(3, 2);
            true
        }
        "addRowAfter" => tr.add_row(),
        "deleteRow" => tr.delete_row(),
        "deleteTable" => tr.delete_table(),
        other => panic!("{other}"),
    }
}

fn play(draft: &mut Draft, op: &serde_json::Value) {
    let arg = op[1].as_str().unwrap_or_default();
    match op[0].as_str().unwrap() {
        "sel" => {
            let from = find(draft, &op[1]);
            let to = if op[2].is_null() { from } else { find(draft, &op[2]) };
            draft.select(Sel::Text { anchor: from, head: to });
        }
        "type" => arg.chars().for_each(|c| draft.type_text(&c.to_string())),
        "cmd" => {
            draft.run(|tr| command(tr, arg, &op[2]));
        }
        "wait" => std::thread::sleep(std::time::Duration::from_millis(op[1].as_u64().unwrap())),
        "key" => {
            let mut parts: Vec<&str> = arg.split('+').collect();
            let name = parts.pop().unwrap();
            let mods = Mods { shift: parts.contains(&"Shift"), ctrl: parts.contains(&"Control"), alt: parts.contains(&"Alt"), ..Mods::default() };
            let key = match name {
                "Enter" => Key::Enter,
                "Backspace" => Key::Backspace,
                "Delete" => Key::Delete,
                "Tab" => Key::Tab,
                "ArrowLeft" => Key::Left,
                "ArrowRight" => Key::Right,
                "ArrowUp" => Key::Up,
                "ArrowDown" => Key::Down,
                letter => Key::Command(letter.chars().next().unwrap()),
            };
            let pressed = press(draft, &key, mods, None, false);
            if let Pressed::Up { lines, extend } = pressed {
                draft.leave_block(lines < 0, extend);
            }
        }
        "paste" => draft.paste_from(Some(arg).filter(|html| !html.is_empty()), op[2].as_str().unwrap(), false),
        other => panic!("{other}"),
    }
}

#[test]
fn keys_do_what_they_did_in_tiptap() {
    let all: Vec<Edited> = serde_json::from_str(include_str!("../../samples/notes-keys.json")).unwrap();
    for g in &all {
        let mut draft = Draft::new(parse(&g.md));
        g.ops.iter().for_each(|op| play(&mut draft, op));
        let ops = serde_json::to_string(&g.ops).unwrap();
        assert_eq!((show(&draft.root.kids), show_sel(draft.sel)), (g.doc.clone(), g.sel.clone()), "{:?} {ops}", g.md);
        assert_eq!(write(&draft.doc()), g.out, "{:?} {ops}", g.md);
    }
}

#[test]
fn from_all_of_the_note_the_arrows_lead_to_its_ends() {
    let shift = Mods { shift: true, ..Mods::default() };
    let none = Mods::default();
    let expected =
        [(Key::Left, none, "1"), (Key::Right, none, "20"), (Key::Up, none, "1"), (Key::Down, none, "20"), (Key::Left, shift, "1..19")];
    for (key, mods, sel) in expected {
        let mut draft = Draft::new(parse("one two\n\nthree four"));
        draft.select(Sel::All);
        press(&mut draft, &key, mods, None, false);
        assert_eq!(show_sel(draft.sel), sel, "{key:?}");
    }
}
