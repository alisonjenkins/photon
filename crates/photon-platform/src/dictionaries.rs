//! The spelling dictionaries installed on this device.

/// A Hunspell dictionary's two files, as text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DictionaryFiles {
    /// The `.aff` file: how words change.
    pub affixes: String,
    /// The `.dic` file: the words.
    pub words: String,
}

/// Where the spelling dictionaries come from.
pub trait Dictionaries: Send + Sync {
    /// The languages there is a dictionary for, such as `en_GB`, in order.
    fn languages(&self) -> Vec<String>;

    /// The language the user's desktop speaks, such as `en_GB`, if it says.
    fn own_language(&self) -> Option<String>;

    /// The dictionary for `language`.
    ///
    /// # Errors
    /// The system's error when there is none or it cannot be read.
    fn read(&self, language: &str) -> std::io::Result<DictionaryFiles>;
}
