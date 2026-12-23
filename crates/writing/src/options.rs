use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The default name of the vocabulary file in the data folder.
const VOCABULARY_FILE: &str = "vocabulary.json";

/// The default name of the user's word list in the data folder.
const USER_DICTIONARY_FILE: &str = "user-dictionary.txt";

/// File locations and word lists for the writing aids.
///
/// Without a data folder, the writing aids neither read nor save user data. The
/// vocabulary starts empty. Learned words and additions made with **Add to
/// Dictionary** last only for the session.
///
/// ```
/// use sitka_gpui_writing::{WordList, WritingOptions};
///
/// let options = WritingOptions::new()
///     .with_data_dir("/home/me/.config/my-app")
///     .with_word_lists([WordList::English, WordList::File("/usr/share/dict/words".into())]);
/// assert_eq!(
///     options.vocabulary_path().unwrap(),
///     std::path::Path::new("/home/me/.config/my-app/vocabulary.json"),
/// );
/// ```
#[derive(Clone, Debug)]
pub struct WritingOptions {
    data_dir: Option<PathBuf>,
    vocabulary_file: String,
    user_dictionary_file: String,
    word_lists: Vec<WordList>,
    vocabulary_cap: u64,
}

impl Default for WritingOptions {
    fn default() -> Self {
        Self {
            data_dir: None,
            vocabulary_file: VOCABULARY_FILE.into(),
            user_dictionary_file: USER_DICTIONARY_FILE.into(),
            word_lists: WordList::defaults(),
            vocabulary_cap: crate::completion::VOCAB_MAX_BYTES,
        }
    }
}

impl WritingOptions {
    /// Returns the defaults. The vocabulary limit is 16 MiB and the file names
    /// are `vocabulary.json` and `user-dictionary.txt`. The bundled English
    /// list is used when the `english` feature is enabled. No data folder is
    /// set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the folder for the vocabulary and the user's word list. You can use
    /// the application's configuration folder. The first save creates the
    /// folder if needed.
    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    /// Sets the file name for the vocabulary learned by word suggestions. It
    /// defaults to `vocabulary.json` in the data folder. The lock file has the
    /// same stem and a `lock` extension in the same folder.
    pub fn with_vocabulary_file(mut self, vocabulary_file: impl Into<String>) -> Self {
        self.vocabulary_file = vocabulary_file.into();
        self
    }

    /// Sets the name of the user dictionary file in the data folder. It
    /// defaults to `user-dictionary.txt`. **Add to Dictionary** appends one
    /// word per line. The dictionary reads this file along with the word lists.
    pub fn with_user_dictionary_file(mut self, user_dictionary_file: impl Into<String>) -> Self {
        self.user_dictionary_file = user_dictionary_file.into();
        self
    }

    /// Replaces the default [`WordList::English`] with the given word lists.
    pub fn with_word_lists(mut self, word_lists: impl IntoIterator<Item = WordList>) -> Self {
        self.word_lists = word_lists.into_iter().collect();
        self
    }

    /// Limits the size of the vocabulary file in bytes. The default is 16 MiB.
    /// If a save would exceed the limit, it drops the rarest entries until the
    /// file fits in seven eighths of the limit.
    ///
    /// The vocabulary uses about 6.5 times its file size in memory (about 100
    /// MB at the default limit). A background save briefly needs that much
    /// again to read any additions from other processes. A smaller limit
    /// retains less of what the user types.
    pub fn with_vocabulary_cap(mut self, bytes: u64) -> Self {
        self.vocabulary_cap = bytes;
        self
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    pub fn vocabulary_file(&self) -> &str {
        &self.vocabulary_file
    }

    pub fn user_dictionary_file(&self) -> &str {
        &self.user_dictionary_file
    }

    pub fn word_lists(&self) -> &[WordList] {
        &self.word_lists
    }

    pub fn vocabulary_cap(&self) -> u64 {
        self.vocabulary_cap
    }

    /// Returns the vocabulary path if a data folder is set.
    pub fn vocabulary_path(&self) -> Option<PathBuf> {
        Some(self.data_dir.as_ref()?.join(&self.vocabulary_file))
    }

    /// Returns the path used by **Add to Dictionary** if a data folder is set.
    pub fn user_dictionary_path(&self) -> Option<PathBuf> {
        Some(self.data_dir.as_ref()?.join(&self.user_dictionary_file))
    }
}

/// On Unix, create files with read and write access for the owner alone. The
/// vocabulary and word list contain text the user wrote.
pub(crate) fn private_file() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    owner_only(&mut options);
    options
}

#[cfg(unix)]
fn owner_only(options: &mut std::fs::OpenOptions) {
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
}

/// Elsewhere a new file takes the folder's permissions.
#[cfg(not(unix))]
fn owner_only(_: &mut std::fs::OpenOptions) {}

/// On Unix, give only the owner read and write access to `path`. Replace the
/// previous mode even if another process created the file.
#[cfg(unix)]
pub(crate) fn make_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
pub(crate) fn make_private(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// A list of words the dictionary accepts. Use one word per line. Blank lines
/// and lines starting with `#` are skipped. Hunspell affix flags (`word/MS`)
/// are stripped without expansion, so a Hunspell `.dic` supplies only stems.
///
/// The dictionary needs at least 10,000 words in total to check spelling. With
/// fewer words it accepts every word. This can happen if you load only the
/// user's word list.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WordList {
    /// American English through SCOWL size 70 (about 170,000 words). Each
    /// accented word is also listed without accents. The `english` feature
    /// bundles this list by default.
    #[cfg(feature = "english")]
    English,
    /// A file read when the dictionary loads. Missing or unreadable files are
    /// skipped.
    File(PathBuf),
    /// Words given as text.
    Text(Arc<str>),
}

impl WordList {
    fn defaults() -> Vec<Self> {
        #[cfg(feature = "english")]
        return vec![Self::English];
        #[cfg(not(feature = "english"))]
        return Vec::new();
    }

    /// The list's words as text, or `None` for a file that can't be read.
    pub(crate) fn read(&self) -> Option<std::borrow::Cow<'static, str>> {
        match self {
            #[cfg(feature = "english")]
            Self::English => Some(std::borrow::Cow::Borrowed(ENGLISH)),
            Self::File(path) => std::fs::read_to_string(path)
                .ok()
                .map(std::borrow::Cow::Owned),
            Self::Text(text) => Some(std::borrow::Cow::Owned(text.to_string())),
        }
    }
}

/// The bundled English word list. See the crate's NOTICE file.
#[cfg(feature = "english")]
const ENGLISH: &str = include_str!("../assets/en.txt");
