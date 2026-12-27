//! Services the app calls directly with the user's own keys, and the client for our own server.

#[cfg(not(target_arch = "wasm32"))]
mod account;
mod answer;
mod assist;
mod cloud;
mod firestore;
mod leaks;
#[cfg(not(target_arch = "wasm32"))]
mod share;
#[cfg(target_arch = "wasm32")]
#[path = "share_web.rs"]
mod share;

#[cfg(not(target_arch = "wasm32"))]
pub use account::{AccountInfo, AccountSession, Changed, Invited, Member, MemberRequest, Provider as LoginProvider, PublishedKey, RemoteRecord, RemoteVault, Server, ServerError, SignedIn, WriteResult};
pub use assist::{assistant_name, is_destructive, AssistContext, AssistError, Assistant, CommandSuggestion};
pub use cloud::{plan_import, CloudClient, CloudError, CloudHost, ExistingHost, HostChange, Provider};
pub use firestore::{earlier, is_later, just_after, unix_seconds, Base, Endpoints, FirebaseAccount, FirebaseError, FirebaseProject, Firestore, StoredRecord, StoredSession, Write};
pub use answer::is_terminal_answer;
pub use leaks::{LeakCheck, LeakError};
#[cfg(not(target_arch = "wasm32"))]
pub use share::{GuestEvents, HostEvents, JoinedTerminal, Participant};
pub use share::SharedTerminal;

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();
