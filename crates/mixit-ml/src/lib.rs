//! Trained models that run on the person's own computer.
//!
//! Every model here is optional. A model is a file the [`models::ModelStore`] downloads
//! once (and checks), and the code that uses it falls back to what MixIt did before
//! when the file is missing, the download fails or the crate is built without the
//! `onnx` feature. Nothing here runs on the audio thread: models run in background jobs
//! and hand their results over the same way decoded tracks are.
//!
//! * [`beats`]: Beat This!, a trained beat and downbeat tracker, as a second opinion
//!   where MixIt's own beat finder is unsure.
//! * [`notes`]: Basic Pitch, which hears the notes a sound plays, for turning a melody
//!   into a pattern on the pads.
//! * [`stems`]: HTDemucs, the trained four-stem splitter (vocals, drums, bass and the
//!   rest).
//! * [`bs_roformer`]: BS-RoFormer SW, the best-quality stem splitter: much cleaner than
//!   HTDemucs and several times slower.
//! * [`scnet`]: an exported SCNet, the four-stem model we train ourselves (and SCNet XL
//!   IHF, the best published one with a clear licence). Not offered in the app yet.
//! * [`sound`]: CLAP, which describes how a track sounds, for search by sound, behind
//!   the `sound` feature.
//! * [`vocal_split`]: Mel-Band RoFormer, which takes the singing out of a track more
//!   cleanly than the stem splitter's vocal stem.
//! * [`voice`]: cleans the mic (echo cancelling and noise removal), behind the `voice`
//!   feature.

pub mod beats;
pub mod bs_roformer;
pub mod models;
pub mod notes;
pub mod roformer;
pub mod scnet;
pub mod sound;
pub mod stems;
pub mod vocal_split;
pub mod voice;

#[derive(Debug, thiserror::Error)]
pub enum MlError {
    #[error("the model file is missing")]
    Missing,
    #[error("this build has no model runtime")]
    NoRuntime,
    #[error("download failed: {0}")]
    Download(String),
    #[error("the downloaded model is damaged (its checksum does not match)")]
    Checksum,
    #[error("the model could not run: {0}")]
    Run(String),
    #[error("stopped")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, MlError>;
