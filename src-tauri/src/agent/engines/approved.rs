//! What a safety test holds for. The test says something of one program, of
//! the switches it was started with and of the account it is signed in to. All
//! of that is in one digest ([`fingerprint`]), which is taken again before
//! every question: another one needs another test.

use super::programs::find::Program;
use super::sign_in::SignIn;
use super::spec::Spec;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// [`fingerprint`] off the runtime.
pub async fn of(spec: &'static Spec, program: &Program, sign_in: &SignIn) -> io::Result<String> {
    let (program, sign_in) = (program.clone(), sign_in.clone());
    let read = tokio::task::spawn_blocking(move || fingerprint(spec, &program, &sign_in));
    read.await.unwrap_or_else(|e| Err(io::Error::other(e)))
}

/// Reads the program's files whole, so it takes up to a second. Blocks.
fn fingerprint(spec: &Spec, program: &Program, sign_in: &SignIn) -> io::Result<String> {
    let files: io::Result<Vec<String>> = program.starts.iter().map(|file| of_file(file)).collect();
    let all = json!([
        files?,
        program.version.to_string(),
        spec.speaks.switches(),
        sign_in.state(),
    ]);
    Ok(hex::encode(Sha256::digest(all.to_string().as_bytes())))
}

/// Which file it is, and what is in it. Its time changes when it is put there
/// again, which is worth another test even where nothing else did.
fn of_file(file: &OsStr) -> io::Result<String> {
    let path = Path::new(file);
    let mut open = File::open(path)?;
    let about = open.metadata()?;
    let changed = about.modified()?.duration_since(UNIX_EPOCH);
    let mut digest = Sha256::new();
    let mut piece = vec![0; 256 * 1024];
    loop {
        match open.read(&mut piece)? {
            0 => break,
            read => digest.update(&piece[..read]),
        }
    }
    Ok(json!([
        path.to_string_lossy(),
        about.len(),
        changed.unwrap_or_default().as_nanos().to_string(),
        hex::encode(digest.finalize()),
    ])
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::engines::programs::tests::SPEC;
    use crate::agent::engines::sign_in::Account;
    use crate::agent::engines::spec::Version;

    #[test]
    fn another_program_account_or_version_is_another_thing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("claude");
        std::fs::write(&path, "one").unwrap();
        let program = |version| Program {
            path: path.clone(),
            starts: vec![path.clone().into()],
            version,
        };
        let same = program(Version(2, 1, 300));
        let first = fingerprint(&SPEC, &same, &SignIn::Out).unwrap();
        assert_eq!(fingerprint(&SPEC, &same, &SignIn::Out).unwrap(), first);
        let newer = program(Version(2, 1, 301));
        assert_ne!(fingerprint(&SPEC, &newer, &SignIn::Out).unwrap(), first);
        let account = SignIn::In(Account {
            email: Some("a@example.com".into()),
            ..Account::default()
        });
        let signed_in = fingerprint(&SPEC, &same, &account).unwrap();
        assert_ne!(signed_in, first);
        assert!(!signed_in.contains("example"));

        // The same size, and the time put back: what is in it still counts.
        let time = path.metadata().unwrap().modified().unwrap();
        std::fs::write(&path, "two").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        drop(file);
        assert_ne!(fingerprint(&SPEC, &same, &SignIn::Out).unwrap(), first);
        std::fs::remove_file(&path).unwrap();
        assert!(fingerprint(&SPEC, &same, &SignIn::Out).is_err());
    }
}
