/// How well someone's connection to a call's media server holds up, as the server rates it.
/// Ordered from best to worst.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LinkQuality {
    /// Nothing worth telling anyone, or nothing known.
    #[default]
    Fine,
    /// Sound and pictures break up.
    Poor,
    /// The server hears nothing from them any more.
    Lost,
}
