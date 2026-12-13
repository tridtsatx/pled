//! The daemon has no frontend localizer. Keep one bundle per active memory language.

use std::sync::{Arc, Mutex};

use pled_harness_embed::{EmbedError, LocalError};
use pled_harness_i18n::{Arg, Localizer, catalog, key, locale};
use pled_harness_memory::{ReindexReport, Scope};

use super::Core;

pub(super) struct Messages(Localizer);

impl Core {
    pub(super) fn memory_messages(&self) -> Arc<Messages> {
        static CURRENT: Mutex<Option<(String, Arc<Messages>)>> = Mutex::new(None);
        let config = self.config();
        let preference = &config.ui.language;
        let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((language, messages)) = &*current
            && language == preference
        {
            return messages.clone();
        }
        let available: Vec<_> = catalog::embedded_codes()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let code = locale::negotiate(&locale::requested(preference), &available);
        let messages = Arc::new(Messages(Localizer::load(&code, &Default::default()).0));
        *current = Some((preference.clone(), messages.clone()));
        messages
    }
}

impl Messages {
    pub(super) fn text(&self, key: &str, args: &[(&str, Arg)]) -> String {
        self.0.get(key, args).unwrap_or_else(|| key.to_owned())
    }

    pub(super) fn embed_error(&self, error: EmbedError) -> String {
        match error {
            EmbedError::NoModel => self.text(key!("app-memory-no-model"), &[]),
            EmbedError::UnknownRoute(route) => {
                self.text(key!("app-memory-unknown-route"), &[("route", route.into())])
            }
            EmbedError::NotEmbeddingModel(route) => {
                self.text(key!("app-memory-wrong-kind"), &[("route", route.into())])
            }
            EmbedError::Provider(e) => self.text(
                key!("app-memory-provider-error"),
                &[("error", e.to_string().into())],
            ),
            EmbedError::Local(e) => self.local_error(e),
        }
    }

    pub(super) fn local_error(&self, error: LocalError) -> String {
        match error {
            LocalError::Unknown(model) => {
                self.text(key!("app-memory-unknown-local"), &[("model", model.into())])
            }
            LocalError::NotDownloaded { model } => {
                self.text(key!("app-memory-missing"), &[("model", model.into())])
            }
            LocalError::SizeMismatch {
                file,
                expected,
                got,
            } => self.text(
                key!("app-memory-size"),
                &[
                    ("file", file.into()),
                    ("expected", expected.into()),
                    ("got", got.into()),
                ],
            ),
            LocalError::ChecksumMismatch {
                file,
                expected,
                got,
            } => self.text(
                key!("app-memory-checksum"),
                &[
                    ("file", file.into()),
                    ("expected", expected.into()),
                    ("got", got.into()),
                ],
            ),
            LocalError::Io(e) => e.to_string(),
            LocalError::Model(detail) | LocalError::Http(detail) => detail,
        }
    }

    pub(super) fn rebuilt(&self, id: String, reports: Vec<ReindexReport>) -> String {
        let parts: Vec<_> = reports
            .into_iter()
            .map(|r| {
                let scope = match r.scope {
                    Scope::Global => key!("app-memory-global"),
                    Scope::Project => key!("app-memory-project"),
                };
                self.text(
                    key!("app-memory-report"),
                    &[
                        ("scope", self.text(scope, &[]).into()),
                        ("embedded", r.embedded.into()),
                        ("purged", r.purged.into()),
                        ("unindexed", r.unindexed.into()),
                    ],
                )
            })
            .collect();
        self.text(
            key!("app-memory-rebuilt"),
            &[("model", id.into()), ("report", parts.join("; ").into())],
        )
    }
}
