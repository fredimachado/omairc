//! The keychain read a network waits on: registration and startup connect resume only once a
//! deferred read settles, and a failed read refuses the start with the same sentence.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::controller::controller::{Controller, KeychainWait};
use crate::controller::persistence::SecretEdits;
use crate::storage::credentialstore::{
    read_slot, CredentialKey, CredentialState, CredentialStore, DeferringCredentialStore,
    MemoryCredentialStore, PendingRemovals, PURPOSE_PASSWORD, ReadSlot,
};
use crate::storage::profilestore::Profile;
use crate::session::transport::{ConnectionState, Transport};
use crate::storage::Backing;
use crate::util::testdir::TempDir;

use super::credentials::{clock, complete_profile, Loopbacks, NET};
use super::persistence::{disk, launch, libera, save, LIBERA};

struct FailingRead(MemoryCredentialStore);

impl CredentialStore for FailingRead {
    fn durable(&self) -> bool {
        true
    }

    fn read(&self, _key: &CredentialKey) -> Result<Option<String>, String> {
        Err("timed out".to_owned())
    }

    fn write(&mut self, key: &CredentialKey, password: &str) -> CredentialState {
        self.0.write(key, password)
    }

    fn remove(&mut self, key: &CredentialKey) -> CredentialState {
        self.0.remove(key)
    }

    fn pending(&self) -> &crate::storage::credentialstore::PendingRemovals {
        self.0.pending()
    }

    fn pending_mut(&mut self) -> &mut crate::storage::credentialstore::PendingRemovals {
        self.0.pending_mut()
    }
}
use crate::controller::transports::NoTransports;

struct SlowMemoryStore {
    secrets: Arc<Mutex<MemoryCredentialStore>>,
    delay: Duration,
    pending: PendingRemovals,
}

impl CredentialStore for SlowMemoryStore {
    fn durable(&self) -> bool {
        true
    }

    fn read(&self, key: &CredentialKey) -> Result<Option<String>, String> {
        thread::sleep(self.delay);
        self.secrets.lock().expect("lock").read(key)
    }

    fn write(&mut self, key: &CredentialKey, password: &str) -> CredentialState {
        self.secrets.lock().expect("lock").write(key, password)
    }

    fn remove(&mut self, key: &CredentialKey) -> CredentialState {
        self.secrets.lock().expect("lock").remove(key)
    }

    fn pending(&self) -> &PendingRemovals {
        &self.pending
    }

    fn pending_mut(&mut self) -> &mut PendingRemovals {
        &mut self.pending
    }
}

#[test]
fn activate_startup_waits_for_a_deferred_keychain_read() {
    let loopbacks = Loopbacks::default();
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets
        .lock()
        .expect("lock")
        .write(&key, "hunter2");
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay: Duration::from_millis(400),
            pending: PendingRemovals::default(),
        }),
        {
            let secrets = Arc::clone(&secrets);
            move |key| {
                thread::sleep(Duration::from_millis(400));
                secrets.lock().expect("lock").read(key)
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile.clone());
    let started = Instant::now();
    assert_eq!(controller.activate_startup(), 0, "read still in flight");
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "activate_startup blocked on the keyring"
    );
    assert!(controller.session(NET).is_none());
    assert_eq!(
        controller.pending_startup_connect_ids(),
        vec![NET.to_owned()],
        "startup connect waits on the keychain"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.session(NET).is_none() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        read_slot(controller.credentials.as_ref(), &profile, PURPOSE_PASSWORD),
        ReadSlot::Ready(Ok(Some("hunter2".to_owned())))
    );
    assert!(
        controller.session(NET).is_some(),
        "poll resumes startup connect after the keychain settles"
    );
    assert_eq!(
        controller
            .session(NET)
            .expect("session")
            .upload_credential()
            .1
            .expose(),
        "hunter2"
    );
    assert!(controller.pending_startup_connect_ids().is_empty());
}

#[test]
fn read_slot_returns_loading_without_waiting_on_the_keyring() {
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets
        .lock()
        .expect("lock")
        .write(&key, "hunter2");
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay: Duration::from_secs(2),
            pending: PendingRemovals::default(),
        }),
        {
            let secrets = Arc::clone(&secrets);
            move |key| {
                thread::sleep(Duration::from_secs(2));
                secrets.lock().expect("lock").read(key)
            }
        },
    );
    let started = Instant::now();
    assert_eq!(
        read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD),
        ReadSlot::Loading
    );
    assert!(started.elapsed() < Duration::from_millis(50));
}

#[test]
fn activate_startup_skips_a_profile_whose_saved_password_cannot_be_read() {
    let mut controller =
        Controller::with_backing(clock(), Box::new(NoTransports), Backing::Ephemeral);
    controller.credentials = Box::new(FailingRead(MemoryCredentialStore::default()));
    controller.profiles.insert(NET.to_owned(), complete_profile());
    assert_eq!(controller.activate_startup(), 0);
    assert!(controller.session(NET).is_none());
    assert!(controller.pending_startup_connect_ids().is_empty());
}

#[test]
fn poll_credential_reads_clears_a_failed_startup_connect() {
    let loopbacks = Loopbacks::default();
    let profile = complete_profile();
    let attempts = Arc::new(Mutex::new(0_u32));
    let store = DeferringCredentialStore::new(
        Box::new(MemoryCredentialStore::default()),
        {
            let attempts = Arc::clone(&attempts);
            move |_key| {
                thread::sleep(Duration::from_millis(400));
                *attempts.lock().expect("lock") += 1;
                Err("timed out".to_owned())
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile);
    controller.await_keychain(NET, KeychainWait::Registration);
    assert_eq!(controller.activate_startup(), 0, "read still in flight");
    assert!(
        controller.keychain_waits.contains_key(NET),
        "load_stored leaves the network pending until credentials settle"
    );
    assert_eq!(
        controller.pending_startup_connect_ids(),
        vec![NET.to_owned()],
        "startup connect waits on the keychain"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while !controller.pending_startup_connect_ids().is_empty()
        && Instant::now() < deadline
    {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(controller.pending_startup_connect_ids().is_empty());
    assert!(controller.session(NET).is_none());
    assert_eq!(
        controller.last_error_for(NET),
        Some("The saved password could not be read from secure storage.")
    );
    assert_eq!(*attempts.lock().expect("lock"), 1);
}

#[test]
fn poll_credential_reads_starts_a_startup_connect_after_a_deferred_read() {
    let loopbacks = Loopbacks::default();
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets
        .lock()
        .expect("lock")
        .write(&key, "hunter2");
    let attempts = Arc::new(Mutex::new(0_u32));
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay: Duration::from_millis(400),
            pending: PendingRemovals::default(),
        }),
        {
            let secrets = Arc::clone(&secrets);
            let attempts = Arc::clone(&attempts);
            move |key| {
                thread::sleep(Duration::from_millis(400));
                *attempts.lock().expect("lock") += 1;
                secrets.lock().expect("lock").read(key)
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile.clone());
    controller.await_keychain(NET, KeychainWait::Registration);
    assert_eq!(controller.activate_startup(), 0, "read still in flight");
    assert_eq!(
        controller.pending_startup_connect_ids(),
        vec![NET.to_owned()]
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.session(NET).is_none() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        controller.pending_startup_connect_ids().is_empty(),
        "startup connect leaves the pending set once settled"
    );
    assert!(
        controller.session(NET).is_some(),
        "poll resumes startup connect after the keychain settles"
    );
    assert_eq!(
        controller
            .session(NET)
            .expect("session")
            .upload_credential()
            .1
            .expose(),
        "hunter2"
    );
    assert_eq!(*attempts.lock().expect("lock"), 1);
}

#[test]
fn save_profile_reports_loading_instead_of_refusing_apply() {
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets
        .lock()
        .expect("lock")
        .write(&key, "hunter2");
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay: Duration::from_secs(2),
            pending: PendingRemovals::default(),
        }),
        {
            let secrets = Arc::clone(&secrets);
            move |key| {
                thread::sleep(Duration::from_secs(2));
                secrets.lock().expect("lock").read(key)
            }
        },
    );
    let loopbacks = Loopbacks::default();
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile.clone());
    let outcome = controller.save_profile(profile.clone(), SecretEdits::default());
    assert_eq!(outcome.password, CredentialState::Loading);
    assert!(controller.connect_allowed_after_save(&profile, &outcome));
    let started = Instant::now();
    assert!(
        !controller.start(NET),
        "start must not open a session while the keychain read is in flight"
    );
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "start blocked on the keyring"
    );
    assert!(controller.session(NET).is_none());
    assert_eq!(controller.last_error_for(NET), None);
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.session(NET).is_none() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        controller.session(NET).is_some(),
        "poll opens the session after the deferred read settles"
    );
    assert_eq!(
        controller
            .session(NET)
            .expect("session")
            .upload_credential()
            .1
            .expose(),
        "hunter2"
    );
}

#[test]
fn a_deferred_read_error_is_not_cached_forever() {
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets
        .lock()
        .expect("lock")
        .write(&key, "hunter2");
    let attempts = Arc::new(Mutex::new(0_u32));
    let store = DeferringCredentialStore::new(
        Box::new(MemoryCredentialStore::default()),
        {
            let secrets = Arc::clone(&secrets);
            let attempts = Arc::clone(&attempts);
            move |key| {
                let mut count = attempts.lock().expect("lock");
                *count += 1;
                if *count == 1 {
                    Err("timed out".to_owned())
                } else {
                    secrets.lock().expect("lock").read(key)
                }
            }
        },
    );
    assert_eq!(
        read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD),
        ReadSlot::Loading
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut first_answer = ReadSlot::Loading;
    while Instant::now() < deadline {
        first_answer = read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD);
        if matches!(first_answer, ReadSlot::Ready(Err(_))) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        first_answer,
        ReadSlot::Ready(Err("timed out".to_owned()))
    );
    for _ in 0..5 {
        assert_eq!(
            read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD),
            ReadSlot::Ready(Err("timed out".to_owned())),
            "a settled Err stays until retry_read"
        );
    }
    assert_eq!(*attempts.lock().expect("lock"), 1);
    store.retry_read(&key);
    // Inflight is the race-free stand-in for Loading: read_slot may settle a
    // finished worker before this thread observes Loading.
    assert!(
        store.deferred_read_inflight(&key),
        "retry_read starts one new worker before settle"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut answer = ReadSlot::Loading;
    while Instant::now() < deadline {
        answer = read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD);
        if !matches!(answer, ReadSlot::Loading) {
            break;
        }
        store.poll_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        answer,
        ReadSlot::Ready(Ok(Some("hunter2".to_owned())))
    );
    assert_eq!(*attempts.lock().expect("lock"), 2);
    assert_eq!(
        read_slot(store.as_ref(), &profile, PURPOSE_PASSWORD),
        ReadSlot::Ready(Ok(Some("hunter2".to_owned()))),
        "a second read_slot alone must not be the retry"
    );
    assert_eq!(*attempts.lock().expect("lock"), 2);
}

#[test]
fn poll_credential_reads_refuses_two_failed_startup_connects() {
    let loopbacks = Loopbacks::default();
    let net_a = "net-a";
    let net_b = "net-b";
    let profile_a = Profile {
        host: "irc.a.example".to_owned(),
        nick: "fred".to_owned(),
        secret_saved: true,
        connect_on_startup: true,
        ..Profile::new(net_a)
    };
    let profile_b = Profile {
        host: "irc.b.example".to_owned(),
        nick: "fred".to_owned(),
        secret_saved: true,
        connect_on_startup: true,
        ..Profile::new(net_b)
    };
    let key_a = CredentialKey::for_profile(&profile_a, PURPOSE_PASSWORD);
    let key_b = CredentialKey::for_profile(&profile_b, PURPOSE_PASSWORD);
    let attempts = Arc::new(Mutex::new(BTreeMap::<String, u32>::new()));
    let store = DeferringCredentialStore::new(
        Box::new(MemoryCredentialStore::default()),
        {
            let attempts = Arc::clone(&attempts);
            move |key| {
                *attempts
                    .lock()
                    .expect("lock")
                    .entry(key.network_id.clone())
                    .or_insert(0) += 1;
                thread::sleep(Duration::from_millis(400));
                Err("timed out".to_owned())
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(net_a.to_owned(), profile_a);
    controller.profiles.insert(net_b.to_owned(), profile_b);
    controller.await_keychain(net_a, KeychainWait::Registration);
    controller.await_keychain(net_b, KeychainWait::Registration);
    assert_eq!(controller.activate_startup(), 0, "reads still in flight");
    let mut pending = controller.pending_startup_connect_ids();
    pending.sort();
    assert_eq!(
        pending,
        vec![net_a.to_owned(), net_b.to_owned()],
        "startup connect waits on both keychains"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while !controller.pending_startup_connect_ids().is_empty() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(controller.pending_startup_connect_ids().is_empty());
    assert!(controller.session(net_a).is_none());
    assert!(controller.session(net_b).is_none());
    assert_eq!(
        controller.last_error_for(net_a),
        Some("The saved password could not be read from secure storage.")
    );
    assert_eq!(
        controller.last_error_for(net_b),
        Some("The saved password could not be read from secure storage.")
    );
    let attempt_counts = attempts.lock().expect("lock").clone();
    assert_eq!(attempt_counts.get(net_a), Some(&1));
    assert_eq!(attempt_counts.get(net_b), Some(&1));
    controller.poll_credential_reads();
    assert!(
        !controller.credentials.deferred_read_inflight(&key_a),
        "settled Err must not leave a password read in flight for net-a"
    );
    assert!(
        !controller.credentials.deferred_read_inflight(&key_b),
        "settled Err must not leave a password read in flight for net-b"
    );
    let attempt_counts = attempts.lock().expect("lock").clone();
    assert_eq!(attempt_counts.get(net_a), Some(&1));
    assert_eq!(attempt_counts.get(net_b), Some(&1));
}

#[test]
fn a_network_waiting_on_a_keychain_read_neither_registers_nor_connects() {
    let loopbacks = Loopbacks::default();
    let profile = complete_profile();
    let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    secrets.lock().expect("lock").write(&key, "hunter2");
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay: Duration::from_millis(400),
            pending: PendingRemovals::default(),
        }),
        {
            let secrets = Arc::clone(&secrets);
            move |key| {
                thread::sleep(Duration::from_millis(400));
                secrets.lock().expect("lock").read(key)
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile);
    controller.await_keychain(NET, KeychainWait::Registration);
    assert_eq!(controller.activate_startup(), 0, "read still in flight");
    for _ in 0..5 {
        controller.poll_credential_reads();
        assert!(controller.session(NET).is_none(), "nothing registers yet");
        assert_eq!(loopbacks.opened(), 0, "no transport was opened");
        assert_eq!(controller.last_error_for(NET), None, "nothing was refused");
        thread::sleep(Duration::from_millis(5));
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.session(NET).is_none() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(controller.session(NET).is_some(), "a settled read runs");
    assert_eq!(loopbacks.opened(), 1, "the session was built once");
}

/// A controller whose password read for `complete_profile` answers after `delay`: with the
/// secret held when `readable`, or with a timeout.
fn slow_read_controller(delay: Duration, readable: bool) -> (Controller, Loopbacks) {
    let loopbacks = Loopbacks::default();
    let profile = complete_profile();
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    if readable {
        let key = CredentialKey::for_profile(&profile, PURPOSE_PASSWORD);
        secrets.lock().expect("lock").write(&key, "hunter2");
    }
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay,
            pending: PendingRemovals::default(),
        }),
        move |key| {
            thread::sleep(delay);
            if readable {
                secrets.lock().expect("lock").read(key)
            } else {
                Err("timed out".to_owned())
            }
        },
    );
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;
    controller.profiles.insert(NET.to_owned(), profile);
    (controller, loopbacks)
}

fn settle(controller: &mut Controller) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !controller.keychain_waits.is_empty() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_registration_and_a_startup_connect_merge_to_one_wait() {
    let mut controller = Controller::new(clock());
    controller.await_keychain(NET, KeychainWait::Registration);
    controller.await_keychain(NET, KeychainWait::StartupConnect);
    assert_eq!(controller.keychain_waits.len(), 1, "one wait per network");
    assert_eq!(
        controller.keychain_waits.get(NET),
        Some(&KeychainWait::StartupConnect)
    );

    let mut other = Controller::new(clock());
    other.await_keychain(NET, KeychainWait::StartupConnect);
    other.await_keychain(NET, KeychainWait::Registration);
    assert_eq!(
        other.keychain_waits.get(NET),
        Some(&KeychainWait::StartupConnect),
        "a startup connect is never downgraded to a registration"
    );
    assert_eq!(other.pending_startup_connect_ids(), vec![NET.to_owned()]);
}

#[test]
fn start_while_the_read_is_loading_does_not_downgrade_the_wait() {
    let (mut controller, loopbacks) =
        slow_read_controller(Duration::from_millis(300), true);
    controller.await_keychain(NET, KeychainWait::Registration);
    assert!(!controller.start(NET), "the read is still in flight");
    assert_eq!(
        controller.keychain_waits.get(NET),
        Some(&KeychainWait::StartupConnect)
    );
    controller.await_keychain(NET, KeychainWait::Registration);
    assert_eq!(
        controller.keychain_waits.get(NET),
        Some(&KeychainWait::StartupConnect)
    );
    assert!(controller.session(NET).is_none());
    assert_eq!(loopbacks.opened(), 0);
    settle(&mut controller);
    assert!(controller.session(NET).is_some(), "the settled read starts it");
    assert_eq!(loopbacks.opened(), 1, "built once, not per queue");
}

#[test]
fn a_settled_registration_wait_registers_without_connecting() {
    let (mut controller, loopbacks) =
        slow_read_controller(Duration::from_millis(300), true);
    controller.await_keychain(NET, KeychainWait::Registration);
    controller.poll_credential_reads();
    assert!(controller.session(NET).is_none(), "the read is in flight");
    settle(&mut controller);
    assert!(controller.keychain_waits.is_empty());
    assert!(controller.session(NET).is_some());
    assert_eq!(loopbacks.opened(), 1);
    assert_eq!(controller.last_error_for(NET), None);
}

#[test]
fn an_unreadable_registration_wait_is_dropped_without_a_refusal() {
    let (mut controller, loopbacks) =
        slow_read_controller(Duration::from_millis(100), false);
    controller.await_keychain(NET, KeychainWait::Registration);
    settle(&mut controller);
    assert!(controller.keychain_waits.is_empty(), "the wait is gone");
    assert!(controller.session(NET).is_none());
    assert_eq!(loopbacks.opened(), 0);
    assert_eq!(
        controller.last_error_for(NET),
        None,
        "only a startup connect says the password could not be read"
    );
}

#[test]
fn applying_a_network_with_no_saved_password_connects_on_the_first_press() {
    // A durable keychain that holds nothing and answers each read after a moment, as the
    // Secret Service does: the server-password check reads the current slot, then the
    // legacy one, and the legacy read is still out when Apply starts the network.
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    let delay = Duration::from_millis(100);
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay,
            pending: PendingRemovals::default(),
        }),
        move |key| {
            thread::sleep(delay);
            secrets.lock().expect("lock").read(key)
        },
    );
    let loopbacks = Loopbacks::default();
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;

    // The shell's Apply: save, then start when the save allows it.
    let outcome = controller.save_profile(complete_profile(), SecretEdits::default());
    let saved = controller.profile(NET).expect("saved").clone();
    let allowed = controller.connect_allowed_after_save(&saved, &outcome);
    let started = allowed && (controller.start(NET) || controller.connects_after_keychain(NET));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !controller.keychain_waits.is_empty() && Instant::now() < deadline {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        allowed,
        "a save with no password to read lets Apply start the network"
    );
    assert!(
        started,
        "Apply counts the wait as started, so the sheet closes"
    );
    assert_eq!(controller.last_error_for(NET), None, "nothing was refused");
    assert_ne!(
        loopbacks.get(NET).state(),
        ConnectionState::Disconnected,
        "the first press connects, once the keychain has answered"
    );
}

#[test]
fn applying_a_new_host_to_a_network_with_no_saved_password_connects_on_the_first_press() {
    // The keychain key carries the host, so a new host is a slot nobody has read yet:
    // Apply's own check starts that read, and must wait for it rather than refuse.
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    let delay = Duration::from_millis(100);
    let store = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay,
            pending: PendingRemovals::default(),
        }),
        move |key| {
            thread::sleep(delay);
            secrets.lock().expect("lock").read(key)
        },
    );
    let loopbacks = Loopbacks::default();
    let mut controller =
        Controller::with_backing(clock(), Box::new(loopbacks.clone()), Backing::Ephemeral);
    controller.credentials = store;

    let apply = |controller: &mut Controller, profile: Profile| {
        let outcome = controller.save_profile(profile, SecretEdits::default());
        let saved = controller.profile(NET).expect("saved").clone();
        let started = controller.connect_allowed_after_save(&saved, &outcome)
            && (controller.start(NET) || controller.connects_after_keychain(NET));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !controller.keychain_waits.is_empty() && Instant::now() < deadline {
            controller.poll_credential_reads();
            thread::sleep(Duration::from_millis(5));
        }
        started
    };
    assert!(
        apply(&mut controller, complete_profile()),
        "the first Apply starts"
    );

    let moved = Profile {
        host: "other.example".to_owned(),
        ..complete_profile()
    };
    assert!(
        apply(&mut controller, moved),
        "Apply on a new host starts too"
    );
    assert_eq!(controller.last_error_for(NET), None, "nothing was refused");
    assert_ne!(
        loopbacks.get(NET).state(),
        ConnectionState::Disconnected,
        "the new host connects on the first press"
    );
}

#[test]
fn a_network_with_no_saved_password_connects_on_launch() {
    let dir = TempDir::new("startup-no-password");
    let backing = disk(&dir);
    {
        let mut first = launch(&backing, Box::new(Loopbacks::default()));
        save(
            &mut first,
            Profile {
                connect_on_startup: true,
                ..libera(NET)
            },
        );
        save(&mut first, libera(LIBERA));
    }

    // The next launch reads a durable, empty keychain that answers after a moment, as the
    // Secret Service does. The reads that loading starts are still out at activate_startup.
    let secrets = Arc::new(Mutex::new(MemoryCredentialStore::default()));
    let delay = Duration::from_millis(100);
    let loopbacks = Loopbacks::default();
    let mut controller = Controller::with_backing(clock(), Box::new(loopbacks.clone()), backing);
    controller.credentials = DeferringCredentialStore::new(
        Box::new(SlowMemoryStore {
            secrets: Arc::clone(&secrets),
            delay,
            pending: PendingRemovals::default(),
        }),
        move |key| {
            thread::sleep(delay);
            secrets.lock().expect("lock").read(key)
        },
    );
    controller.load_stored();
    assert!(!controller.profile(NET).expect("loaded").secret_saved);
    assert_eq!(controller.activate_startup(), 0, "the read is still out");
    let deadline = Instant::now() + Duration::from_secs(3);
    while (loopbacks.opened() < 2 || !controller.keychain_waits.is_empty())
        && Instant::now() < deadline
    {
        controller.poll_credential_reads();
        thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(loopbacks.opened(), 2, "both networks are registered");
    assert_eq!(controller.last_error_for(NET), None, "nothing was refused");
    assert_eq!(
        loopbacks.get(NET).state(),
        ConnectionState::Connecting,
        "it connects once the keychain has answered"
    );
    assert_eq!(
        loopbacks.get(LIBERA).state(),
        ConnectionState::Idle,
        "one that did not ask is registered and left alone"
    );
}
