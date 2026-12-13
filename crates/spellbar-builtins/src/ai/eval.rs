//! The app's prompts for the evaluation harness ([`spellbar_ai::eval`]): writing tools,
//! translations and questions are asked exactly as the features ask them.

use spellbar_ai::eval::{PlainPrompts, Prompt, Prompts};
use spellbar_ai::ipc::{Constraint, Message};

use super::builtin::{self, Builtin};
use super::translate;

/// The suites kept in the repository, by name, with their text.
pub const SUITES: &[(&str, &str)] = &[
    ("writing", include_str!("../../evals/writing.json")),
    ("translation", include_str!("../../evals/translation.json")),
    ("tools", include_str!("../../evals/tools.json")),
];

/// Builds prompts as Spellbar's features do.
#[derive(Debug, Default, Clone, Copy)]
pub struct BuiltinPrompts;

impl Prompts for BuiltinPrompts {
    fn build(&self, prompt: &Prompt) -> Result<(Vec<Message>, Option<Constraint>), String> {
        match prompt {
            Prompt::Writing {
                writing,
                input,
                argument,
            } => {
                let tool =
                    Builtin::find(writing).ok_or_else(|| format!("no writing tool {writing}"))?;
                Ok((tool.messages(input, argument.as_deref()), None))
            }
            Prompt::Translate { translate, target } => {
                let language =
                    translate::find(target).ok_or_else(|| format!("no language {target}"))?;
                Ok((
                    translate::messages(translate, language, translate::alternate(language)),
                    Some(Constraint::Json {
                        schema: translate::schema(),
                    }),
                ))
            }
            Prompt::Question { question } => Ok((builtin::question(question), None)),
            Prompt::Messages { .. } => PlainPrompts.build(prompt),
        }
    }
}

#[cfg(test)]
mod tests {
    use spellbar_ai::eval::Suite;

    use super::*;

    #[test]
    fn every_suite_reads_and_builds_its_prompts() {
        for (name, text) in SUITES {
            let suite = Suite::parse(text).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(suite.suite, *name);
            assert!(suite.tasks.len() >= 5, "{name} has few tasks");
            for task in &suite.tasks {
                BuiltinPrompts
                    .build(&task.prompt)
                    .unwrap_or_else(|error| panic!("{name}/{}: {error}", task.id));
            }
        }
    }

    #[test]
    fn translations_carry_their_schema() {
        let (messages, constraint) = BuiltinPrompts
            .build(&Prompt::Translate {
                translate: "Bonjour".into(),
                target: "German".into(),
            })
            .expect("built");
        assert!(messages[1].content.contains("into German"));
        assert!(matches!(constraint, Some(Constraint::Json { .. })));
    }
}
