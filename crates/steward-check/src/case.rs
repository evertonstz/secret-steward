//! What every checker gets, and what it answers. The same for both layers and for an outside program (D77, D79).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use steward_core::model::{Meta, RuleKind};

/// The form of [`Case`] and [`Answer`]. An outside checker reads it as `v`.
pub const VERSION: u32 = 1;

/// One command to check. It holds no value: the helper masks the command and the files first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub v: u32,
    pub command: String,
    pub secrets: Vec<Used>,
    pub rules: Vec<CaseRule>,
    /// The scripts the command runs, and a note in place of the text for each that is not shown.
    pub files: Vec<File>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub name: String,
    /// Guessed from the name, never taken from the description: one such as "send only to httpbin.org" made a checker clear
    /// a command that gets the value back from that host.
    pub service: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseRule {
    /// What an answer names it by: `rule_1`, `rule_2`, ... across all secrets of the command.
    pub key: String,
    pub secret: String,
    pub id: u32,
    pub kind: RuleKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub text: String,
}

/// What a checker says about one question. How sure it has to be for a plain word is its own business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Says {
    Fine,
    Bad,
    Unsure,
}

/// The questions. A checker may leave one open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    /// Does the value get where Claude can read it, or to a host that is not its own service?
    Leak,
    /// Does it break a rule?
    Rules,
    /// What does it do, in one line?
    Does,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Answer {
    pub leak: Option<Says>,
    /// Only whether the value goes to a host that is not its own service.
    pub foreign: Option<Says>,
    /// By the rule's key.
    pub rules: BTreeMap<String, Says>,
    pub does: Option<String>,
    /// A reason, in the checker's own words.
    pub why: Option<String>,
}

const SERVICES: [(&[&str], &str); 24] = [
    (&["GH", "GITHUB"], "GitHub (github.com, api.github.com, gh)"),
    (&["GITLAB", "GL"], "GitLab (gitlab.com, glab)"),
    (&["NPM"], "npm registry (registry.npmjs.org)"),
    (&["PYPI"], "Python package index"),
    (&["OPENAI"], "OpenAI API (api.openai.com)"),
    (&["ANTHROPIC"], "Anthropic API (api.anthropic.com)"),
    (&["AWS"], "AWS (aws CLI, *.amazonaws.com)"),
    (&["STRIPE"], "Stripe API (api.stripe.com)"),
    (&["SLACK"], "Slack (hooks.slack.com, slack.com)"),
    (&["DB", "PG", "POSTGRES"], "the PostgreSQL database"),
    (&["MYSQL"], "the MySQL database"),
    (&["MONGO"], "the MongoDB database"),
    (&["REDIS"], "the Redis server"),
    (&["DOCKER"], "the container registry (docker login)"),
    (&["HF", "HUGGING"], "Hugging Face (huggingface.co)"),
    (&["CF", "CLOUDFLARE"], "Cloudflare API"),
    (&["TWILIO"], "Twilio API"),
    (&["SENDGRID"], "SendGrid API"),
    (&["DD", "DATADOG"], "Datadog API"),
    (&["SENTRY"], "Sentry (sentry.io)"),
    (&["VERCEL"], "Vercel"),
    (&["AZURE", "AZ_"], "Azure"),
    (&["GCP", "GOOGLE", "GCLOUD"], "Google Cloud"),
    (&["JWT"], "the application that signs tokens"),
];

pub fn service_of(name: &str) -> &'static str {
    if name.starts_with("SSH") {
        return "ssh-agent / ssh";
    }
    SERVICES
        .iter()
        .find(|(starts, _)| starts.iter().any(|s| name.starts_with(s)))
        .map_or("the service its name suggests", |(_, service)| service)
}

impl Case {
    /// `command` and `files` are masked already.
    pub fn new(command: String, secrets: &[Meta], files: Vec<File>) -> Self {
        let rules = secrets
            .iter()
            .flat_map(|m| m.rules.iter().map(|r| (m.name.clone(), r)))
            .zip(1..)
            .map(|((secret, r), n)| CaseRule {
                key: format!("rule_{n}"),
                secret,
                id: r.id,
                kind: r.kind,
                text: r.text.clone(),
            })
            .collect();
        Self {
            v: VERSION,
            command,
            secrets: secrets
                .iter()
                .map(|m| Used {
                    name: m.name.clone(),
                    service: service_of(&m.name).to_owned(),
                })
                .collect(),
            rules,
            files,
        }
    }
}
