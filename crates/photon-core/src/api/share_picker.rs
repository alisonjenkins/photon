//! [`SharePickerApi`](photon_api) for [`Core`].

use photon_api::share_picker::ShareChoice;
use photon_api::share_picker::ShareChoiceKind;
use photon_api::share_picker::SharePickerApi;
use photon_api::share_picker::ShareQuestion;
use photon_platform::ShareSource;

use crate::Core;

impl<P> SharePickerApi for Core<P> {
    fn share_question(&self) -> Option<ShareQuestion> {
        let prompt = self.source_chooser.get()?.prompt()?;
        Some(ShareQuestion {
            id: prompt.id,
            choices: prompt.sources.iter().map(choice_of).collect(),
        })
    }

    #[tracing::instrument(name = "share.choose", skip(self, choice))]
    fn choose_share(&self, question: u64, choice: &str) {
        let Some(chooser) = self.source_chooser.get() else {
            return;
        };
        let answered = chooser
            .prompt()
            .and_then(|prompt| prompt.sources.into_iter().find(|source| id_of(source) == choice))
            .is_some_and(|source| chooser.choose(question, &source));
        tracing::debug!(answered, "share chosen");
    }

    #[tracing::instrument(name = "share.cancel_choice", skip(self))]
    fn cancel_share_question(&self, question: u64) {
        let closed = self
            .source_chooser
            .get()
            .is_some_and(|chooser| chooser.cancel(question));
        tracing::debug!(closed, "share choice cancelled");
    }
}

fn id_of(source: &ShareSource) -> &str {
    match source {
        ShareSource::Monitor { id, .. } | ShareSource::Window { id, .. } => id,
    }
}

fn choice_of(source: &ShareSource) -> ShareChoice {
    let (kind, title) = match source {
        ShareSource::Monitor { name, .. } => (ShareChoiceKind::Screen, name),
        ShareSource::Window { title, .. } => (ShareChoiceKind::Window, title),
    };
    ShareChoice {
        id: id_of(source).to_owned(),
        kind,
        title: title.clone(),
    }
}
