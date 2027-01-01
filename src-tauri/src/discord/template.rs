//! Puts the lines for Discord together from the user's templates (#37), in the syntax of Jinja2.
//! Pure. Neither a template nor what comes out of it may get to the log: both can have names in them.

use std::collections::BTreeMap;

use minijinja::value::Value;
use minijinja::{Environment, Error, ErrorKind, UndefinedBehavior};

use super::name_parts::{INDEX_FIELD, NameParts};
use crate::error::AppError;

/// The first line of a new folder: the title of its AniList entry, or the name of the file.
pub const DEFAULT_LINE1: &str = "{{ anilist or file }}";

/// Fields that do not come from the file name regex.
const FILE_FIELD: &str = "file";
const TITLE_FIELD: &str = "title";
const ANILIST_FIELD: &str = "anilist";

/// How much work one template may do. A usual one needs less than a hundredth of it.
const FUEL: u64 = 10_000;

/// In bytes. The library goes one level deeper into the stack for each `not` or `+ 1` in a row, and
/// with a few thousand of them the whole app would end (fewer in a debug build).
const MAX_LENGTH: usize = 1000;

/// Everything a template can use about one file. `None` = not known. No `Debug`, so that the names
/// cannot get to the log by mistake.
#[derive(Clone, Default)]
pub struct Fields {
    /// The name of the file without the extension.
    pub file: Option<String>,
    /// The title written in the file.
    pub title: Option<String>,
    /// The title of the AniList entry.
    pub anilist: Option<String>,
    pub name_parts: NameParts,
}

impl Fields {
    /// What is not known, or blank, is left out. With an empty value instead, a template would print
    /// `None` or a gap, and not fail.
    fn context(&self) -> BTreeMap<String, Value> {
        let mut context = BTreeMap::new();
        let mut add_text = |name: &str, text: &str| {
            if !text.trim().is_empty() {
                context.insert(name.to_string(), Value::from(text));
            }
        };
        for (name, text) in [
            (FILE_FIELD, &self.file),
            (TITLE_FIELD, &self.title),
            (ANILIST_FIELD, &self.anilist),
        ] {
            if let Some(text) = text {
                add_text(name, text);
            }
        }
        for (name, text) in &self.name_parts.groups {
            add_text(name, text);
        }
        // A number, so that a template can count with it: `{{ index - 12 }}`.
        if let Some(index) = self.name_parts.index {
            context.insert(INDEX_FIELD.to_string(), Value::from(index));
        }
        context
    }

    /// Every field filled, for trying a template out. `1`, because a group is often a number.
    fn sample(groups: &[String]) -> Self {
        let text = Some("Sample".to_string());
        Self {
            file: text.clone(),
            title: text.clone(),
            anilist: text,
            name_parts: NameParts {
                index: Some(1),
                groups: groups
                    .iter()
                    .map(|name| (name.clone(), "1".to_string()))
                    .collect(),
            },
        }
    }
}

/// Fills templates in. Made once, because it holds all the filters of the language.
pub struct Renderer {
    environment: Environment<'static>,
}

impl Default for Renderer {
    fn default() -> Self {
        let mut environment = Environment::new();
        // A missing field is an error, except in `a or b` and `{% if a %}`. The plain `Strict` refuses
        // those too.
        environment.set_undefined_behavior(UndefinedBehavior::SemiStrict);
        environment.set_fuel(Some(FUEL));
        // The only value that a template can put into itself. Printing one like that never ends: it
        // overflows the stack, whatever the fuel, and the whole app with it.
        environment.remove_global("namespace");
        Self { environment }
    }
}

impl Renderer {
    /// `None` when a field that the template needs is missing, or on any other error. The length is
    /// not checked here.
    pub fn render(&self, template: &str, fields: &Fields) -> Option<String> {
        self.environment.render_str(template, fields.context()).ok()
    }

    /// Like `check`, and the line must not be blank: without it nothing would ever be shown.
    pub fn check_first_line(&self, template: &str, groups: &[String]) -> Result<(), AppError> {
        if template.trim().is_empty() {
            return Err(AppError::EmptyFirstLine);
        }
        self.check(template, groups)
    }

    /// Finds the mistakes of a template before it is saved, because later it would only show nothing.
    /// `groups` are the names of the groups in the file name regex.
    pub fn check(&self, template: &str, groups: &[String]) -> Result<(), AppError> {
        if template.len() > MAX_LENGTH {
            return Err(AppError::TemplateTooLong);
        }
        let compiled = self
            .environment
            .template_from_str(template)
            .map_err(template_error)?;

        let sample = Fields::sample(groups).context();
        // Functions such as `range` are in this list too.
        let mut unknown: Vec<String> = compiled
            .undeclared_variables(false)
            .into_iter()
            .filter(|name| !sample.contains_key(name))
            .filter(|name| !self.environment.globals().any(|(global, _)| global == name))
            .collect();
        // A set has no order, and the message should not change from one check to the next.
        unknown.sort();
        if let Some(name) = unknown.into_iter().next() {
            let mut available = vec![FILE_FIELD, TITLE_FIELD, ANILIST_FIELD, INDEX_FIELD];
            available.extend(groups.iter().map(String::as_str));
            return Err(AppError::UnknownTemplateField {
                name,
                available: available.join(", "),
            });
        }

        // Some mistakes show only when the template runs, e.g. an unknown filter.
        if let Err(error) = compiled.render(sample.clone()) {
            // Not a mistake: a dictionary may have no text for the sample.
            if error.kind() != ErrorKind::UndefinedError {
                return Err(template_error(error));
            }
        }
        // In `anilist or file|uper` the filter runs only without the first field, so each one is
        // left out in turn. With more alternatives several have to be missing, so then they are left
        // out one after another, the name of the file last, as the one that is always there.
        // A branch that no sample gets to, e.g. `{% if type == 'OP' %}`, is not checked.
        let mut trials = Vec::new();
        for name in sample.keys() {
            let mut fields = sample.clone();
            fields.remove(name);
            trials.push(fields);
        }
        let mut order = vec![ANILIST_FIELD, TITLE_FIELD, INDEX_FIELD];
        order.extend(groups.iter().map(String::as_str));
        order.push(FILE_FIELD);
        let mut fields = sample;
        for name in order {
            fields.remove(name);
            trials.push(fields.clone());
        }
        for fields in trials {
            // Only unknown names count here: other errors may come from the gap itself.
            if let Err(error) = compiled.render(fields)
                && is_unknown_name(&error)
            {
                return Err(template_error(error));
            }
        }
        Ok(())
    }
}

fn is_unknown_name(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::UnknownFilter
            | ErrorKind::UnknownFunction
            | ErrorKind::UnknownTest
            | ErrorKind::UnknownMethod
    )
}

/// Without the name and the line that the library adds: the template is one line and has no name.
fn template_error(error: Error) -> AppError {
    let reason = match error.detail() {
        Some(detail) => format!("{}: {detail}", error.kind()),
        None => error.kind().to_string(),
    };
    AppError::InvalidTemplate(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::name_parts::{DEFAULT_PATTERN, NamePattern, RESERVED_GROUPS};

    // The ready set "Opening / Ending" of the window (`folderPresets.ts`).
    const OPENING_REGEX: &str = r"^(?:\d{4}\.? )?(?<name>.+?)(?: EP(?<episode>\d+))?(?: ?(?<type>OPED|OP|ED|IN)(?<number>\d*))?$";
    const OPENING_LINE1: &str = "{{ anilist or name }}";
    const OPENING_LINE2: &str = "{% if episode %}Episode {{ episode }} {% endif %}{{ {'OP': 'Opening', 'ED': 'Ending', 'IN': 'Insert', 'OPED': 'Opening / Ending'}[type] }} {{ number or '' }}";

    fn fields(regex: &str, file: &str) -> Fields {
        Fields {
            file: Some(file.to_string()),
            title: None,
            anilist: None,
            name_parts: NamePattern::new(regex).unwrap().parse(file),
        }
    }

    #[track_caller]
    fn check_render(template: &str, fields: &Fields, expected: Option<&str>) {
        let text = Renderer::default().render(template, fields);
        assert_eq!(text.as_deref(), expected, "{template}");
    }

    #[test]
    fn first_known_alternative_is_used() {
        let mut fields = fields("", "Show - 02");
        check_render("{{ anilist or title or file }}", &fields, Some("Show - 02"));
        check_render("{{ anilist or title }}", &fields, None);
        fields.title = Some("  ".to_string());
        check_render("{{ anilist or title or file }}", &fields, Some("Show - 02"));
        fields.title = Some("Title".to_string());
        check_render("{{ anilist or title or file }}", &fields, Some("Title"));
        fields.anilist = Some("Season".to_string());
        check_render("{{ anilist or title or file }}", &fields, Some("Season"));
    }

    #[test]
    fn missing_field_shows_nothing_unless_it_is_optional() {
        let fields = fields(DEFAULT_PATTERN, "Show");
        check_render("Episode {{ index }}", &fields, None);
        check_render("Show{{ index or '' }}", &fields, Some("Show"));
        check_render(
            "Show{% if index %} {{ index }}{% endif %}",
            &fields,
            Some("Show"),
        );
        check_render("", &fields, Some(""));
    }

    #[test]
    fn openings_and_endings() {
        for (file, line1, line2) in [
            ("0160. Show S2 P2 OP2", "Show S2 P2", Some("Opening 2")),
            ("0033 Show ED", "Show", Some("Ending ")),
            ("Show S1ED", "Show S1", Some("Ending ")),
            ("0385. Show! IN1", "Show!", Some("Insert 1")),
            ("0363. Show OPED1", "Show", Some("Opening / Ending 1")),
            (
                "0458. Show S2 EP13 ED1",
                "Show S2",
                Some("Episode 13 Ending 1"),
            ),
            ("0218. Show EP0 ED", "Show", Some("Episode 0 Ending ")),
            ("0196. Show EP2 IN", "Show", Some("Episode 2 Insert ")),
            ("0017. Show Dance", "Show Dance", None),
        ] {
            let mut fields = fields(OPENING_REGEX, file);
            check_render(OPENING_LINE1, &fields, Some(line1));
            check_render(OPENING_LINE2, &fields, line2);
            fields.anilist = Some("Season".to_string());
            check_render(OPENING_LINE1, &fields, Some("Season"));
        }
    }

    #[test]
    fn dictionary_replaces_the_type() {
        let line = "{{ {'OP': 'Opening'}[type] or type }}";
        for (file, expected) in [
            ("Show OP", Some("Opening")),
            ("Show IN", Some("IN")),
            ("Show", None),
        ] {
            check_render(line, &fields("(?<type>OP|IN)", file), expected);
        }
    }

    #[test]
    fn numbers_can_be_shifted() {
        let default = fields(DEFAULT_PATTERN, "Show - 14");
        check_render("Episode {{ index - 12 }}", &default, Some("Episode 2"));
        let named = fields(r"#(?<number>\d+)", "Show #14");
        check_render("{{ number|int - 12 }}", &named, Some("2"));
        check_render("{{ number - 12 }}", &named, None);
    }

    #[test]
    fn text_is_not_changed() {
        let fields = fields("", r#"<b> & "a" {{ file }}"#);
        check_render("{{ file }}", &fields, Some(r#"<b> & "a" {{ file }}"#));
    }

    #[test]
    fn template_that_works_without_an_end_is_stopped() {
        let fields = fields("", "Show");
        for template in [
            "{% for a in range(9999) %}{% for b in range(9999) %}x{% endfor %}{% endfor %}",
            "{{ 'x' * 100000000 }}",
        ] {
            check_render(template, &fields, None);
            assert!(matches!(check(template), Err(AppError::InvalidTemplate(_))));
        }
    }

    fn check(template: &str) -> Result<(), AppError> {
        let groups = ["type".to_string(), "number".to_string()];
        Renderer::default().check_first_line(template, &groups)
    }

    #[test]
    fn correct_templates_pass_the_check() {
        for template in [
            DEFAULT_LINE1,
            "{{ anilist }}",
            "Episode {{ index }}",
            "{{ index - 12 }}",
            "{{ number|int - 12 }}",
            "{{ type }} {{ number or '' }}",
            // no text for the sample in the dictionary
            "{{ {'OP': 'Opening'}[type] }}",
            "{% set name = file|upper %}{{ name }}",
            "{% for i in range(3) %}{{ loop.index }}{% endfor %}",
            "Only text",
        ] {
            let result = check(template);
            assert!(result.is_ok(), "{template}: {result:?}");
        }
        assert!(Renderer::default().check("", &[]).is_ok());
    }

    #[test]
    fn opening_lines_pass_the_check() {
        let groups = NamePattern::new(OPENING_REGEX).unwrap().group_names();
        let renderer = Renderer::default();
        assert!(renderer.check_first_line(OPENING_LINE1, &groups).is_ok());
        assert!(renderer.check(OPENING_LINE2, &groups).is_ok());
    }

    #[test]
    fn mistakes_are_found_before_saving() {
        for template in [
            "{{ file",
            "{% if file %}",
            "{{ file|uper }}",
            "{{ anilist or file|uper }}",
            "{{ anilist or title or file|uper }}",
            "{{ type or number or file|uper }}",
            "{{ anilist or title or index or type or number or file|uper }}",
            "{{ files() }}",
            "{{ number - 12 }}",
            "{{ file - 12 }}",
        ] {
            assert!(check(template).is_err(), "{template}");
        }
        for template in ["", "  "] {
            assert!(matches!(check(template), Err(AppError::EmptyFirstLine)));
        }
        let error = check("{{ anlist or file }}").unwrap_err();
        assert_eq!(
            error.to_string(),
            "unknown field \"anlist\"; available: file, title, anilist, index, type, number"
        );
    }

    /// Would end the whole test process, not only fail.
    #[test]
    fn longest_template_does_not_overflow_the_stack() {
        for (part, end) in [("not ", "1 }}"), ("-", "1 }}"), ("1+", "1 }}")] {
            let repeats = (MAX_LENGTH - "{{ ".len() - end.len()) / part.len();
            let template = format!("{{{{ {}{end}", part.repeat(repeats));
            let result = check(&template);
            assert!(!matches!(result, Err(AppError::TemplateTooLong)), "{part}");
        }
        let nested = "{% if 1 %}".repeat(MAX_LENGTH / 10);
        assert!(matches!(check(&nested), Err(AppError::InvalidTemplate(_))));
        let too_long = check(&"x".repeat(MAX_LENGTH + 1));
        assert!(matches!(too_long, Err(AppError::TemplateTooLong)));
    }

    /// Would end the whole test process too, not only fail.
    #[test]
    fn value_that_contains_itself_cannot_be_made() {
        for template in [
            "{% set ns = namespace() %}{% set ns.s = ns %}{{ ns }}",
            "{% set d = dict() %}{% set d.s = d %}{{ d }}",
        ] {
            assert!(check(template).is_err(), "{template}");
            check_render(template, &Fields::default(), None);
        }
    }

    /// A group with the name of a function would take its place, and without a match the function
    /// would take the place of the group.
    #[test]
    fn names_of_functions_are_reserved() {
        let renderer = Renderer::default();
        for (name, _) in renderer.environment.globals() {
            assert!(RESERVED_GROUPS.contains(&name), "{name}");
        }
    }
}
