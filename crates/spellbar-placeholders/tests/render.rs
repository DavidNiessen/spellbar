//! End-to-end tests through the public API with a deterministic context.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use spellbar_placeholders::jiff::ZonedDateTime;
use spellbar_placeholders::{
    ArgumentId, ArgumentSpec, Arguments, Context, RenderError, Rendered, Severity, Template, escape,
};

/// A context with a fixed clock, a fixed clipboard history and a seeded random generator. It
/// records which methods were called.
struct Fake {
    now: ZonedDateTime,
    clipboard: Vec<String>,
    selection: Option<String>,
    snippets: HashMap<String, String>,
    results: HashMap<String, String>,
    seed: Cell<u64>,
    calls: RefCell<Vec<&'static str>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            now: at("2026-12-11T09:05:07.25+01:00[Europe/Berlin]"),
            clipboard: vec!["  current clip ".into(), "older".into()],
            selection: Some("Selected Text".into()),
            snippets: HashMap::new(),
            results: [
                ("6*7", "42"),
                ("21 * 2", "42"),
                ("100 usd in eur", "92 EUR"),
            ]
            .into_iter()
            .map(|(expression, result)| (expression.to_owned(), result.to_owned()))
            .collect(),
            seed: Cell::new(7),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn at(time: &str) -> Self {
        Self {
            now: at(time),
            ..Self::new()
        }
    }

    fn with_snippet(mut self, name: &str, text: &str) -> Self {
        self.snippets.insert(name.to_owned(), text.to_owned());
        self
    }

    fn log(&self, call: &'static str) {
        self.calls.borrow_mut().push(call);
    }
}

impl Context for Fake {
    fn now(&self) -> ZonedDateTime {
        self.log("now");
        self.now.clone()
    }

    fn clipboard(&self, offset: usize) -> Option<String> {
        self.log("clipboard");
        self.clipboard.get(offset).cloned()
    }

    fn selection(&self) -> Option<String> {
        self.log("selection");
        self.selection.clone()
    }

    fn snippet(&self, name: &str) -> Option<String> {
        self.log("snippet");
        self.snippets.get(name).cloned()
    }

    fn calculate(&self, expression: &str) -> Option<String> {
        self.log("calculate");
        self.results.get(expression).cloned()
    }

    /// `SplitMix64`, so tests get varied but repeatable numbers.
    fn random_u64(&self) -> u64 {
        self.log("random");
        let state = self.seed.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.seed.set(state);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

fn at(time: &str) -> ZonedDateTime {
    time.parse().expect("a valid zoned date-time")
}

fn render_with(context: &Fake, source: &str, arguments: &Arguments) -> Rendered {
    let template = Template::parse(source);
    assert!(
        !template.has_errors(),
        "{source}: {:?}",
        template.diagnostics()
    );
    template.render(context, arguments).expect("renders")
}

fn render(source: &str) -> String {
    render_with(&Fake::new(), source, &Arguments::new()).text
}

fn render_error(context: &Fake, source: &str, arguments: &Arguments) -> RenderError {
    Template::parse(source)
        .render(context, arguments)
        .expect_err("fails to render")
}

#[test]
fn clipboard_and_selection() {
    assert_eq!(render("[{clipboard}]"), "[  current clip ]");
    assert_eq!(render("[{clipboard offset=0}]"), "[  current clip ]");
    assert_eq!(render("[{clipboard offset=1}]"), "[older]");
    assert_eq!(render("{selection}"), "Selected Text");
    let context = Fake::new();
    let missing = render_error(&context, "{clipboard offset=2}", &Arguments::new());
    assert_eq!(missing, RenderError::NoClipboard { offset: 2 });
    let context = Fake {
        selection: None,
        clipboard: Vec::new(),
        ..Fake::new()
    };
    assert_eq!(
        render_error(&context, "{selection}", &Arguments::new()),
        RenderError::NoSelection
    );
    let missing = render_error(&context, "{clipboard}", &Arguments::new());
    assert_eq!(missing.to_string(), "the clipboard holds no text");
}

#[test]
fn modifiers_apply_left_to_right() {
    assert_eq!(render("{clipboard | trim | uppercase}"), "CURRENT CLIP");
    assert_eq!(render("{clipboard|uppercase|trim}"), "CURRENT CLIP");
    assert_eq!(
        render("{selection | lowercase | capitalize}"),
        "Selected Text"
    );
    assert_eq!(
        render("{selection | capitalize | lowercase}"),
        "selected text"
    );
    assert_eq!(
        render("{clipboard | trim | percent-encode}"),
        "current%20clip"
    );
    assert_eq!(
        render("{clipboard | percent-encode | trim}"),
        "%20%20current%20clip%20"
    );
    assert_eq!(
        render("{clipboard | trim | percent-encode | lowercase}"),
        "current%20clip"
    );
    let context = Fake::new();
    let arguments = Arguments::new().with("q", "say \"hi\"\n");
    let text = render_with(
        &context,
        r#"{"text": "{argument name=q | json-stringify}"}"#,
        &arguments,
    );
    assert_eq!(text.text, r#"{"text": "say \"hi\"\n"}"#);
    assert_eq!(render("{selection | raw}"), "Selected Text");
}

#[test]
fn dates_with_formats_and_styles() {
    assert_eq!(render("{date}"), "Dec 11, 2026");
    assert_eq!(render("{time}"), "9:05 AM");
    assert_eq!(render("{datetime}"), "Dec 11, 2026, 9:05 AM");
    assert_eq!(render("{day}"), "Friday");
    assert_eq!(render("{date format=short}"), "12/11/26");
    assert_eq!(render("{date format=long}"), "December 11, 2026");
    assert_eq!(render("{date format=full}"), "Friday, December 11, 2026");
    assert_eq!(render("{date format=iso}"), "2026-12-11");
    assert_eq!(render("{time format=medium}"), "9:05:07 AM");
    assert_eq!(render("{time format=long}"), "9:05:07 AM CET");
    assert_eq!(render("{time format=full}"), "9:05:07 AM GMT+01:00");
    assert_eq!(render("{time format=iso}"), "09:05:07");
    assert_eq!(render("{datetime format=iso}"), "2026-12-11T09:05:07+01:00");
    assert_eq!(render("{day format=short}"), "Fri");
    assert_eq!(render("{day format=iso}"), "5");
    assert_eq!(
        render(r#"{date format="EEEE, d. MMMM yyyy 'um' HH:mm:ss.SSS"}"#),
        "Friday, 11. December 2026 um 09:05:07.250"
    );
    assert_eq!(render(r#"{time format="h 'o''clock' a"}"#), "9 o'clock AM");
    assert_eq!(render("{date format=yyyyMMdd | lowercase}"), "20261211");
}

#[test]
fn date_offsets_are_calendar_aware() {
    assert_eq!(render("{date format=iso offset=+3d}"), "2026-12-14");
    assert_eq!(render("{date format=iso offset=-2w}"), "2026-11-27");
    assert_eq!(render("{date format=iso offset=+1M}"), "2027-01-11");
    assert_eq!(
        render(r#"{datetime format=iso offset="+1y 2h"}"#),
        "2027-12-11T11:05:07+01:00"
    );
    assert_eq!(render("{time format=HH:mm offset=-30m}"), "08:35");
    assert_eq!(render("{day offset=+1d}"), "Saturday");
    assert_eq!(
        render(r#"{date format=iso offset="-1d 23h"}"#),
        "2026-12-09"
    );

    let month_end = Fake::at("2026-03-31T10:00+02:00[Europe/Berlin]");
    let none = Arguments::new();
    let feb = render_with(&month_end, "{date format=iso offset=-1M}", &none);
    assert_eq!(feb.text, "2026-02-28");
    let leap = Fake::at("2024-01-31T10:00+01:00[Europe/Berlin]");
    assert_eq!(
        render_with(&leap, "{date format=iso offset=+1M}", &none).text,
        "2024-02-29"
    );

    // Berlin moved its clocks forward on 2026-03-29.
    let dst = Fake::at("2026-03-28T12:00+01:00[Europe/Berlin]");
    let source = "{datetime format=iso offset=+1d} {datetime format=iso offset=+24h}";
    assert_eq!(
        render_with(&dst, source, &none).text,
        "2026-03-29T12:00:00+02:00 2026-03-29T13:00:00+02:00"
    );

    let late = Fake::at("9999-12-01T00:00+00:00[UTC]");
    let error = render_error(&late, "{date offset=+1M}", &none);
    assert_eq!(error, RenderError::DateOutOfRange);
}

#[test]
fn uuid_and_random_are_deterministic_with_a_seeded_context() {
    let first = render("{uuid}");
    assert_eq!(first, render("{uuid}"));
    assert_eq!(first.len(), 36);
    assert_eq!(first.as_bytes()[14], b'4');
    assert!(
        matches!(first.as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
        "{first}"
    );
    assert!(
        first
            .chars()
            .all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_uppercase())
    );
    assert_ne!(
        render("{uuid} {uuid}").split(' ').collect::<Vec<_>>().len(),
        1
    );

    let context = Fake::new();
    for _ in 0..200 {
        let number: i64 = render_with(&context, "{random}", &Arguments::new())
            .text
            .parse()
            .expect("a number");
        assert!((1..=100).contains(&number));
        let number: i64 = render_with(&context, "{random min=-3 max=3}", &Arguments::new())
            .text
            .parse()
            .expect("a number");
        assert!((-3..=3).contains(&number));
        let pick = render_with(
            &context,
            r#"{random from="red, green ,blue"}"#,
            &Arguments::new(),
        );
        assert!(
            ["red", "green", "blue"].contains(&pick.text.as_str()),
            "{}",
            pick.text
        );
    }
    assert_eq!(render("{random min=5 max=5}"), "5");
}

#[test]
fn every_random_value_shows_up() {
    let context = Fake::new();
    let mut seen = [false; 6];
    for _ in 0..200 {
        let number: usize = render_with(&context, "{random min=0 max=5}", &Arguments::new())
            .text
            .parse()
            .expect("a number");
        seen[number] = true;
    }
    assert_eq!(seen, [true; 6]);
}

#[test]
fn cursor_counts_characters_not_bytes() {
    let rendered = render_with(&Fake::new(), "héllo 😀 {cursor}wörld", &Arguments::new());
    assert_eq!(rendered.text, "héllo 😀 wörld");
    assert_eq!(rendered.cursor, Some(8));

    let arguments = Arguments::new().with("name", "Zoë 👩‍💻");
    let rendered = render_with(
        &Fake::new(),
        "Hi {argument name=name}, {cursor}!",
        &arguments,
    );
    // The emoji is three characters: woman, zero width joiner, laptop.
    assert_eq!(rendered.cursor, Some(12));
    assert_eq!(
        rendered.text.chars().take(12).collect::<String>(),
        "Hi Zoë 👩‍💻, "
    );

    let rendered = render_with(&Fake::new(), "a{cursor}b{cursor}c", &Arguments::new());
    assert_eq!((rendered.text.as_str(), rendered.cursor), ("abc", Some(1)));
    assert_eq!(
        render_with(&Fake::new(), "abc", &Arguments::new()).cursor,
        None
    );
    assert_eq!(
        render_with(&Fake::new(), "{cursor}", &Arguments::new()).cursor,
        Some(0)
    );
}

#[test]
fn arguments_are_deduplicated_and_numbered() {
    let template = Template::parse(
        "{argument name=b} {argument} {argument name=a default=x options=\"x, y\"} \
         {argument name=b | uppercase} {argument default=z} {calculator expression=\"{argument}\"}",
    );
    assert!(
        template.diagnostics().is_empty(),
        "{:?}",
        template.diagnostics()
    );
    let spec = |id: ArgumentId, default: Option<&str>, options: &[&str]| ArgumentSpec {
        id,
        default: default.map(str::to_owned),
        options: options.iter().map(|&option| option.to_owned()).collect(),
    };
    assert_eq!(
        template.arguments(),
        [
            spec("b".into(), None, &[]),
            spec(ArgumentId::Positional(1), None, &[]),
            spec("a".into(), Some("x"), &["x", "y"]),
            spec(ArgumentId::Positional(2), Some("z"), &[]),
            spec(ArgumentId::Positional(3), None, &[]),
        ]
    );
}

#[test]
fn argument_values_defaults_and_options() {
    let context = Fake::new();
    let source = "{argument name=who} and {argument name=who | uppercase}: {argument} {argument}";
    let arguments = Arguments::new()
        .with("who", "ada")
        .with(1, "one")
        .with(2, "two");
    assert_eq!(
        render_with(&context, source, &arguments).text,
        "ada and ADA: one two"
    );

    let error = render_error(
        &context,
        source,
        &Arguments::new().with("who", "ada").with(1, "x"),
    );
    assert_eq!(
        error,
        RenderError::MissingArgument {
            id: ArgumentId::Positional(2)
        }
    );

    let source = "{argument name=size default=M options=\"S,M,L\"} {argument name=size}";
    assert_eq!(render_with(&context, source, &Arguments::new()).text, "M M");
    let large = Arguments::new().with("size", "L");
    assert_eq!(render_with(&context, source, &large).text, "L L");
    let error = render_error(&context, source, &Arguments::new().with("size", "XL"));
    assert_eq!(
        error,
        RenderError::InvalidArgument {
            id: "size".into(),
            value: "XL".into()
        }
    );

    // The first occurrence sets the default, even when a later one gives another.
    let template = Template::parse("{argument name=a} {argument name=a default=x}");
    assert_eq!(template.diagnostics()[0].severity, Severity::Warning);
    assert_eq!(
        template.render(&context, &Arguments::new()),
        Err(RenderError::MissingArgument { id: "a".into() })
    );
    let empty = Arguments::new().with("q", "");
    assert_eq!(
        render_with(&context, "[{argument name=q}]", &empty).text,
        "[]"
    );
}

#[test]
fn snippets_expand_recursively() {
    let context = Fake::new()
        .with_snippet("sig", "Best,\n{argument name=me}{snippet name=footer}")
        .with_snippet("footer", "\n-- {snippet name=company | uppercase}")
        .with_snippet("company", "spellbar {cursor}inc");
    let arguments = Arguments::new().with("me", "Ada");
    let rendered = render_with(&context, "Thanks!\n{snippet name=sig}", &arguments);
    assert_eq!(rendered.text, "Thanks!\nBest,\nAda\n-- SPELLBAR INC");
    // The cursor in a snippet with modifiers is ignored.
    assert_eq!(rendered.cursor, None);

    let context = Fake::new().with_snippet("greeting", "Hello {cursor}there");
    let rendered = render_with(&context, "😀 {snippet name=greeting}", &Arguments::new());
    assert_eq!(
        (rendered.text.as_str(), rendered.cursor),
        ("😀 Hello there", Some(8))
    );
}

#[test]
fn snippet_errors() {
    let none = Arguments::new();
    let context = Fake::new()
        .with_snippet("a", "a{snippet name=b}")
        .with_snippet("b", "b{snippet name=c}")
        .with_snippet("c", "c{snippet name=a}")
        .with_snippet("self", "{snippet name=self}");
    let error = render_error(&context, "{snippet name=a}", &none);
    assert_eq!(
        error,
        RenderError::SnippetCycle {
            chain: vec!["a".into(), "b".into(), "c".into(), "a".into()]
        }
    );
    assert_eq!(
        error.to_string(),
        "snippets include each other in a loop: a → b → c → a"
    );
    let error = render_error(&context, "{snippet name=self}", &none);
    assert_eq!(
        error,
        RenderError::SnippetCycle {
            chain: vec!["self".into(), "self".into()]
        }
    );
    let error = render_error(&context, "{snippet name=nope}", &none);
    assert_eq!(
        error,
        RenderError::UnknownSnippet {
            name: "nope".into()
        }
    );

    let mut deep = Fake::new();
    for level in 0..30 {
        deep = deep.with_snippet(
            &format!("s{level}"),
            &format!("{{snippet name=s{}}}", level + 1),
        );
    }
    let RenderError::SnippetTooDeep { chain } = render_error(&deep, "{snippet name=s0}", &none)
    else {
        panic!("expected SnippetTooDeep");
    };
    assert_eq!(chain.len(), 17);
    assert_eq!(chain.first().map(String::as_str), Some("s0"));

    let wide = Fake::new()
        .with_snippet("a", &"{snippet name=b}".repeat(40))
        .with_snippet("b", &"{snippet name=c}".repeat(40))
        .with_snippet("c", "x");
    assert_eq!(
        render_error(&wide, "{snippet name=a}", &none),
        RenderError::TooManySnippets
    );
    // The same snippet many times side by side is fine.
    let repeated = Fake::new().with_snippet("x", "x");
    let text = render_with(&repeated, &"{snippet name=x}".repeat(500), &none).text;
    assert_eq!(text, "x".repeat(500));
}

#[test]
fn resolving_snippets_reveals_their_arguments_and_needs() {
    let context = Fake::new()
        .with_snippet("sig", "{argument name=me} {argument} {clipboard offset=1}")
        .with_snippet("loop", "{snippet name=loop}");
    let template = Template::parse("{argument} {snippet name=sig} {argument name=me}");
    assert!(template.needs().snippets);
    assert_eq!(template.needs().clipboard, None);
    assert_eq!(template.arguments().len(), 2);

    let resolved = template
        .resolve_snippets(|name| context.snippet(name))
        .expect("resolves");
    let ids: Vec<ArgumentId> = resolved
        .arguments()
        .into_iter()
        .map(|spec| spec.id)
        .collect();
    assert_eq!(
        ids,
        [
            ArgumentId::Positional(1),
            "me".into(),
            ArgumentId::Positional(2)
        ]
    );
    let needs = resolved.needs();
    assert!(!needs.snippets);
    assert_eq!(needs.clipboard, Some(1));

    let arguments = Arguments::new()
        .with(1, "one")
        .with(2, "two")
        .with("me", "Ada");
    let direct = template.render(&context, &arguments).expect("renders");
    assert_eq!(
        direct,
        resolved.render(&context, &arguments).expect("renders")
    );
    assert_eq!(direct.text, "one Ada two older Ada");

    let looping = Template::parse("{snippet name=loop}");
    let error = looping
        .resolve_snippets(|name| context.snippet(name))
        .expect_err("loops");
    assert!(matches!(error, RenderError::SnippetCycle { .. }));
}

#[test]
fn calculator_expressions_can_use_placeholders() {
    assert_eq!(render(r#"{calculator expression="6*7"}"#), "42");
    let context = Fake::new();
    let source = r#"{argument name=n} * 2 = {calculator expression="{argument name=n} * 2"}"#;
    let arguments = Arguments::new().with("n", "21");
    assert_eq!(
        render_with(&context, source, &arguments).text,
        "21 * 2 = 42"
    );
    let source = r#"{calculator expression="{argument name=amount} usd in eur" | lowercase}"#;
    let arguments = Arguments::new().with("amount", "100");
    assert_eq!(render_with(&context, source, &arguments).text, "92 eur");

    let error = render_error(&context, "{calculator expression=1/0}", &Arguments::new());
    assert_eq!(
        error,
        RenderError::CalculationFailed {
            expression: "1/0".into()
        }
    );
}

#[test]
fn url_mode_encodes_values_but_not_the_template() {
    let context = Fake::new().with_snippet("q", "a b");
    let link = |source: &str, arguments: &Arguments| {
        let template = Template::parse(source);
        assert!(!template.has_errors(), "{:?}", template.diagnostics());
        template
            .render_url(&context, arguments)
            .expect("renders")
            .text
    };
    let arguments = Arguments::new()
        .with(1, "rust & jiff/1?")
        .with("url", "https://x.y/?a=1");
    assert_eq!(
        link(
            "https://example.com/search?q={argument}&lang=en US",
            &arguments
        ),
        "https://example.com/search?q=rust%20%26%20jiff%2F1%3F&lang=en US"
    );
    assert_eq!(
        link("{argument name=url | raw}", &arguments),
        "https://x.y/?a=1"
    );
    assert_eq!(
        link("{argument | percent-encode}", &arguments),
        "rust%20%26%20jiff%2F1%3F"
    );
    assert_eq!(
        link("{argument | trim | uppercase}", &arguments),
        "RUST%20%26%20JIFF%2F1%3F"
    );
    assert_eq!(link("x?d={date format=iso}", &arguments), "x?d=2026-12-11");
    assert_eq!(
        link("x?t={time format=iso}", &arguments),
        "x?t=09%3A05%3A07"
    );
    assert_eq!(link("x?s={snippet name=q}", &arguments), "x?s=a%20b");
    assert_eq!(
        link("x?c={clipboard}", &arguments),
        "x?c=%20%20current%20clip%20"
    );
    assert_eq!(
        link(r#"x?n={calculator expression="6*7"}"#, &arguments),
        "x?n=42"
    );
    // Values inside an expression are not encoded on their way to the calculator.
    let amount = Arguments::new().with("a", "100");
    let source = r#"x?v={calculator expression="{argument name=a} usd in eur"}"#;
    assert_eq!(link(source, &amount), "x?v=92%20EUR");
}

#[test]
fn needs_and_static() {
    let template = Template::parse("plain {text} \\{date}");
    assert!(template.is_static());
    assert_eq!(template.needs(), Template::parse("").needs());
    assert!(Template::parse("").is_static());

    let template = Template::parse(
        "{clipboard offset=3} {clipboard} {selection} {time} {random} {argument} {cursor} \
         {calculator expression=1}",
    );
    assert!(!template.is_static());
    let needs = template.needs();
    assert_eq!(needs.clipboard, Some(3));
    assert!(needs.selection && needs.clock && needs.random && needs.arguments);
    assert!(needs.cursor && needs.calculator && !needs.snippets);
    let needs = Template::parse("{uuid}").needs();
    assert!(needs.random && !needs.clock && needs.clipboard.is_none());
    // A malformed placeholder needs nothing.
    let template = Template::parse("{clipboard offset=x}");
    assert!(template.is_static() && template.has_errors());
}

#[test]
fn context_is_only_asked_for_what_is_used() {
    let context = Fake::new();
    let template = Template::parse("{ date } {date: 1} \\{clipboard} {selection nope=1}");
    template
        .render(&context, &Arguments::new())
        .expect("renders");
    assert!(
        context.calls.borrow().is_empty(),
        "{:?}",
        context.calls.borrow()
    );
    render_with(&context, "{date}{time}", &Arguments::new());
    assert_eq!(*context.calls.borrow(), ["now", "now"]);
}

#[test]
fn malformed_placeholders_render_verbatim() {
    let source = "{date nope=1} {uuid | shout} {clipboard |trim";
    let template = Template::parse(source);
    assert_eq!(template.diagnostics().len(), 3);
    assert!(
        template
            .diagnostics()
            .iter()
            .all(|d| d.severity == Severity::Error)
    );
    let text = template
        .render(&Fake::new(), &Arguments::new())
        .expect("renders")
        .text;
    assert_eq!(text, source);
    let first = &template.diagnostics()[0];
    assert_eq!(
        first.to_string(),
        "error at 6..10: `{date}` has no `nope` option; use `format`, `offset`"
    );
}

#[test]
fn escapes_render_literal_braces() {
    assert_eq!(
        render(r"\{date} costs {random min=3 max=3}"),
        "{date} costs 3"
    );
    assert_eq!(render(r"C:\Users\\{selection}"), r"C:\Users\Selected Text");
    assert_eq!(render(r"\\\{uuid}"), r"\{uuid}");
    assert_eq!(render(r"regex \{3\} and \{ x }"), r"regex \{3\} and \{ x }");
}

/// A small deterministic generator for the property tests below.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((self.0 >> 33) % below as u64).expect("small")
    }

    fn text(&mut self, pieces: &[&str], max_pieces: usize) -> String {
        let count = self.next(max_pieces + 1);
        (0..count)
            .map(|_| pieces[self.next(pieces.len())])
            .collect()
    }
}

#[test]
fn text_without_known_placeholders_renders_unchanged() {
    // No piece can complete a placeholder name, so nothing may change.
    let pieces = [
        "{",
        "}",
        "\\",
        "\"",
        "|",
        " ",
        "\t",
        "\n",
        "=",
        "abc",
        "x",
        "zz",
        "é",
        "😀",
        "{a}",
        "{{",
        "}}",
        "\\{",
        "{ab c=\"x\"}",
        "{ x }",
    ];
    let mut random = Lcg(1);
    let context = Fake::new();
    for _ in 0..3000 {
        let text = random.text(&pieces, 12);
        let template = Template::parse(&text);
        assert!(template.is_static(), "{text:?}");
        assert!(template.diagnostics().is_empty(), "{text:?}");
        let rendered = template
            .render(&context, &Arguments::new())
            .expect("renders");
        assert_eq!(rendered.text, text);
        assert_eq!(rendered.cursor, None);
    }
    assert!(context.calls.borrow().is_empty());
}

#[test]
fn escaped_text_always_renders_unchanged() {
    let pieces = [
        "{",
        "}",
        "\\",
        "\\\\",
        "\"",
        "|",
        " ",
        "\n",
        "date",
        "uuid",
        "cursor",
        "{date}",
        "{uuid}",
        "{clipboard | trim}",
        "{argument name=\"x\"}",
        "{snippet name=a}",
        "{time",
        "\\{",
        "é",
        "{calculator expression=\"{argument}\"}",
        "{cursor}",
    ];
    let mut random = Lcg(2);
    let context = Fake::new();
    for _ in 0..3000 {
        let text = random.text(&pieces, 10);
        let template = Template::parse(&escape(&text));
        assert!(
            template.is_static(),
            "{text:?} escaped as {:?}",
            escape(&text)
        );
        assert!(template.diagnostics().is_empty(), "{text:?}");
        let rendered = template
            .render(&context, &Arguments::new())
            .expect("renders");
        assert_eq!(rendered.text, text, "escaped as {:?}", escape(&text));
    }
    assert!(context.calls.borrow().is_empty());
}

#[test]
fn placeholders_between_arbitrary_text_leave_the_text_alone() {
    // Pieces with no backslash at the end, so they never escape the placeholder after them.
    let pieces = [
        "{", "}", "\"", "|", " ", "\n", "abc", "é", "{a}", "{x=1}", "{ date }", "ate}",
    ];
    let mut random = Lcg(3);
    let context = Fake::new();
    for _ in 0..2000 {
        let before = random.text(&pieces, 6);
        let after = random.text(&pieces, 6);
        let source = format!("{before}{{clipboard offset=1 | uppercase}}{after}");
        let rendered = Template::parse(&source).render(&context, &Arguments::new());
        assert_eq!(
            rendered.expect("renders").text,
            format!("{before}OLDER{after}"),
            "{source:?}"
        );
    }
}

#[test]
fn parsing_arbitrary_input_never_panics() {
    let pieces = [
        "{",
        "}",
        "\\",
        "\"",
        "|",
        " ",
        "=",
        "\n",
        "date",
        "argument",
        "name",
        "format",
        "offset",
        "options",
        "from",
        "min",
        "max",
        "expression",
        "calculator",
        "snippet",
        "cursor",
        "uuid",
        "trim",
        "+1d",
        "-",
        "yyyy",
        "'",
        "é",
        ",",
        "0",
        "9",
        "M",
        "random",
        "clipboard",
    ];
    let mut random = Lcg(4);
    let context = Fake::new();
    for _ in 0..5000 {
        let source = random.text(&pieces, 16);
        let template = Template::parse(&source);
        for diagnostic in template.diagnostics() {
            assert!(diagnostic.range.start <= diagnostic.range.end, "{source:?}");
            assert!(
                source.get(diagnostic.range.clone()).is_some(),
                "{source:?}: {diagnostic}"
            );
        }
        // Rendering may fail (no arguments, unknown snippets), but must not panic.
        let _ = template.render(&context, &Arguments::new());
        let _ = template.render_url(&context, &Arguments::new());
        let _ = template.arguments();
        let _ = template.needs();
    }
}
