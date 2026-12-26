//! Adding, changing and removing a bouncer's networks: what is stored, and when.
//! Paired with `tui/internal/connection/bounceredit_test.go`.

use crate::controller::bounceredit::BouncerAnswer;
use crate::controller::persistence::SecretEdits;
use crate::irc::bouncer::{BouncerAttributes, BouncerEdit, BouncerNetwork};
use crate::session::bouncer::EDIT_UNAVAILABLE_MESSAGE;
use crate::storage::credentialstore::{
    CredentialKey, CredentialState, CredentialStore, MemoryCredentialStore, PendingRemovals,
};
use crate::storage::profilestore::Profile;

use super::bouncernetworks::{soju, Bouncer, BOTH, LIBERA, SOJU};
use super::persistence::save;

/// Keeps secrets in memory and answers like an OS keychain that holds them.
#[derive(Default)]
struct Keychain(MemoryCredentialStore);

impl CredentialStore for Keychain {
    fn durable(&self) -> bool {
        true
    }

    fn read(&self, key: &CredentialKey) -> Result<Option<String>, String> {
        self.0.read(key)
    }

    fn write(&mut self, key: &CredentialKey, password: &str) -> CredentialState {
        self.0.write(key, password);
        CredentialState::Available
    }

    fn remove(&mut self, key: &CredentialKey) -> CredentialState {
        self.0.remove(key)
    }

    fn pending(&self) -> &PendingRemovals {
        self.0.pending()
    }

    fn pending_mut(&mut self) -> &mut PendingRemovals {
        self.0.pending_mut()
    }
}

fn listed() -> Bouncer {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.controller.credentials = Box::new(Keychain::default());
    bouncer
}

/// Sets, or with an empty text clears, the password of Libera.
fn password_change(password: &str) -> BouncerEdit {
    let network = BouncerNetwork::default();
    let password = Some(password.to_owned().into());
    BouncerEdit::Change {
        net_id: "42".to_owned(),
        attributes: BouncerAttributes::between(Some(&network), &network, password),
    }
}

impl Bouncer {
    fn stored(&self, network_id: &str) -> Option<String> {
        let key = CredentialKey {
            network_id: network_id.to_owned(),
            username: String::new(),
            host: String::new(),
            purpose: "",
        };
        self.controller.credentials.read(&key).expect("a readable store")
    }

    /// Sends `edit` and has the bouncer answer with `line`.
    fn edited(&mut self, edit: BouncerEdit, line: &str) -> Vec<BouncerAnswer> {
        assert_eq!(self.controller.edit_bouncer(SOJU, edit), Ok(()));
        assert!(self.controller.take_bouncer_answers().is_empty());
        self.inject(SOJU, &format!(":soju {line}\r\n"));
        self.controller.take_bouncer_answers()
    }

    fn conf(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("omairc.conf")).expect("conf")
    }
}

#[test]
fn a_password_is_stored_once_the_bouncer_accepts_it() {
    let mut bouncer = listed();
    let refused = bouncer.edited(
        password_change("letmein"),
        "FAIL BOUNCER UNKNOWN_ERROR CHANGENETWORK :Try later",
    );
    assert_eq!(refused[0].outcome, Err("Try later".to_owned()));
    assert_eq!(bouncer.stored(LIBERA), None);

    let accepted = bouncer.edited(password_change("letmein"), "BOUNCER CHANGENETWORK 42");
    let want = BouncerAnswer {
        bouncer: SOJU.to_owned(),
        outcome: Ok(LIBERA.to_owned()),
    };
    assert_eq!(accepted, [want]);
    assert_eq!(bouncer.stored(LIBERA).as_deref(), Some("letmein"));
    assert!(bouncer.controller.bouncer_password_saved(LIBERA));
    let conf = bouncer.conf();
    assert!(conf.contains("bouncerSecrets=42") && !conf.contains("letmein"), "{conf}");

    bouncer.edited(password_change(""), "BOUNCER CHANGENETWORK 42");
    assert_eq!(bouncer.stored(LIBERA), None);
    assert!(!bouncer.controller.bouncer_password_saved(LIBERA));
    assert!(!bouncer.conf().contains("bouncerSecrets"));
}

#[test]
fn a_password_goes_with_its_network_its_login_and_its_bouncer() {
    let gone: [fn(&mut Bouncer); 3] = [
        |bouncer| bouncer.list(&["43 name=OFTC"]),
        |bouncer| {
            let moved = Profile {
                account: "ana".to_owned(),
                ..soju()
            };
            save(&mut bouncer.controller, moved);
        },
        |bouncer| {
            bouncer.controller.forget_network(SOJU);
        },
    ];
    for (case, leave) in gone.into_iter().enumerate() {
        let mut bouncer = listed();
        bouncer.edited(password_change("letmein"), "BOUNCER CHANGENETWORK 42");
        // Saving the same login keeps it.
        let renamed = Profile {
            name: "Bouncer".to_owned(),
            bouncer_secrets: vec!["42".to_owned()],
            ..soju()
        };
        bouncer.controller.save_profile(renamed, SecretEdits::default());
        assert!(bouncer.stored(LIBERA).is_some(), "case {case}");
        leave(&mut bouncer);
        assert_eq!(bouncer.stored(LIBERA), None, "case {case}");
        assert!(!bouncer.conf().contains("bouncerSecrets"), "case {case}");
    }
}

#[test]
fn an_added_network_is_listed_and_a_removed_one_leaves() {
    let mut bouncer = listed();
    let network = BouncerNetwork {
        host: "irc.ergo.chat".to_owned(),
        ..BouncerNetwork::default()
    };
    let add = BouncerEdit::Add(BouncerAttributes::between(None, &network, None));
    let pushed = "BOUNCER NETWORK 44 name=Ergo\r\n:soju BOUNCER ADDNETWORK 44";
    assert_eq!(bouncer.edited(add, pushed)[0].outcome, Ok("network-1.44".to_owned()));
    let ids = |bouncer: &Bouncer| -> Vec<String> {
        let lists = bouncer.controller.bouncer_lists();
        lists[SOJU].iter().map(|(id, _)| id.clone()).collect()
    };
    assert_eq!(ids(&bouncer), [LIBERA, "network-1.43", "network-1.44"]);

    let delete = BouncerEdit::Delete { net_id: "44".to_owned() };
    bouncer.edited(delete, "BOUNCER NETWORK 44 *\r\n:soju BOUNCER DELNETWORK 44");
    assert_eq!(ids(&bouncer), [LIBERA, "network-1.43"]);
    bouncer.list(&[]);
    assert!(ids(&bouncer).is_empty(), "a bouncer without networks is still one");
}

#[test]
fn an_offline_bouncer_takes_no_edit() {
    let mut bouncer = listed();
    bouncer.controller.manager.stop(SOJU);
    let refused = bouncer.controller.edit_bouncer(SOJU, password_change("letmein"));
    assert_eq!(refused, Err(EDIT_UNAVAILABLE_MESSAGE.to_owned()));
    let unknown = bouncer.controller.edit_bouncer("network-9", password_change("letmein"));
    assert_eq!(unknown, Err(EDIT_UNAVAILABLE_MESSAGE.to_owned()));
    assert!(bouncer.controller.take_bouncer_answers().is_empty());
}
