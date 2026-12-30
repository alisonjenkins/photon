//! New call keys straight over the call's media server (Photon's own, beside the to-device
//! exchange of [`crate::keys`]).
//!
//! When somebody leaves a large call, whoever sends has a new key for everybody who stays. Each
//! needs a message of their own from the homeserver, which takes seconds over hundreds of them.
//! The media server reaches all of them at once, but may not learn the key, nor may the one who
//! left.
//!
//! So each device makes an X25519 key pair for the call, and the others learn its public half in
//! Olm-encrypted messages, which say which device it is from: with every call key it sends, with
//! the word that asks for keys, and in a message of its own ([`event_type`]). Any two devices
//! that have each other's share a secret nobody else has. A new call key then goes to the media
//! server as one packet that has it once for each recipient, encrypted with the secret shared
//! with them. Whoever left is not among them, and nobody else can open or make what is meant for
//! somebody. The key goes through the homeserver as well, so a packet that is lost, or a client
//! that does not know of this, costs nothing but time.
//!
//! A packet, with numbers in network byte order:
//!
//! | bytes | what |
//! |---|---|
//! | 1 | the version, 1 |
//! | 32 | the public key of the sender |
//! | 8 | a counter, never the same twice for one public key |
//! | 1 | the index of the call key |
//! | 40 each | 8 bytes that tell the recipient's entry apart, the key (16) and its tag (16) |
//!
//! An entry is AES-256-GCM with the counter as nonce, over the first 42 bytes. Its key follows
//! from the shared secret, both public keys, the room, and who sends to whom, by HKDF-SHA-256.

use std::collections::BTreeMap;
use std::fmt;

use aes_gcm::Aes256Gcm;
use aes_gcm::Nonce;
use aes_gcm::aead::Aead as _;
use aes_gcm::aead::KeyInit as _;
use aes_gcm::aead::Payload;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use hkdf::Hkdf;
use rand::Rng as _;
use serde_json::Value;
use serde_json::json;
use sha2::Sha256;
use x25519_dalek::PublicKey;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::keys::CallKey;
use crate::keys::KEY_LEN;
use crate::keys::Recipient;
use crate::namespace::extension_name;

const VERSION: u8 = 1;
const PUBLIC_LEN: usize = 32;
const COUNTER_LEN: usize = 8;
const NAME_LEN: usize = 8;
const SEALED_LEN: usize = KEY_LEN + 16;
const ENTRY_LEN: usize = NAME_LEN + SEALED_LEN;
/// The version, the public key, the counter and the index.
const HEADER_LEN: usize = 1 + PUBLIC_LEN + COUNTER_LEN + 1;

/// How many entries go in one packet, which keeps it below the 15 KB that `LiveKit` advises.
const ENTRIES: usize = 300;

/// The most devices whose public keys are kept, so that strangers cannot fill the memory.
const MOST_KNOWN: usize = 1_024;

/// The to-device event type of a message that only brings a public key.
#[must_use]
pub fn event_type() -> String {
    extension_name("call.quick_keys")
}

/// The field a public key is in, in any message that brings one.
#[must_use]
pub fn field() -> String {
    extension_name("quick_key")
}

/// What protects the entries from one device to another.
struct Way {
    /// Tells the entry apart from the others in a packet.
    name: [u8; NAME_LEN],
    key: Zeroizing<[u8; 32]>,
}

impl Way {
    fn new(shared: &Hkdf<Sha256>, room_id: &str, from: &End<'_>, to: &End<'_>) -> Option<Self> {
        let mut bytes = Zeroizing::new([0_u8; NAME_LEN + 32]);
        // No id can hold a zero byte, and the public keys are of one length.
        let info: [&[u8]; 11] = [
            b"photon quick keys 1",
            &[0],
            room_id.as_bytes(),
            &[0],
            from.who.user_id.as_bytes(),
            &[0],
            from.who.device_id.as_bytes(),
            &[0],
            to.who.user_id.as_bytes(),
            &[0],
            to.who.device_id.as_bytes(),
        ];
        let keys: [&[u8]; 3] = [&[0], from.public.as_bytes(), to.public.as_bytes()];
        shared
            .expand(&[info.concat(), keys.concat()].concat(), bytes.as_mut())
            .ok()?;
        let (name, key) = bytes.split_first_chunk::<NAME_LEN>()?;
        Some(Self {
            name: *name,
            key: Zeroizing::new(key.try_into().ok()?),
        })
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(&(*self.key).into())
    }
}

/// One end of a [`Way`].
struct End<'a> {
    who: &'a Recipient,
    public: PublicKey,
}

fn nonce_of(counter: u64) -> Nonce<aes_gcm::aead::consts::U12> {
    let mut nonce = [0_u8; 12];
    for (to, from) in nonce.iter_mut().skip(4).zip(counter.to_be_bytes()) {
        *to = from;
    }
    nonce.into()
}

/// Another device whose public key is known.
struct Known {
    public: PublicKey,
    to_them: Way,
    from_them: Way,
    /// The counter of the last packet of theirs that was opened.
    last: u64,
}

/// This device's key pair for one call, and the others' public keys.
pub struct QuickKeys {
    room_id: String,
    own: Recipient,
    private: StaticSecret,
    public: PublicKey,
    counter: u64,
    known: BTreeMap<Recipient, Known>,
}

impl fmt::Debug for QuickKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuickKeys")
            .field("known", &self.known.len())
            .finish_non_exhaustive()
    }
}

impl QuickKeys {
    /// A fresh key pair of `own`, this device, for the call in `room_id`.
    #[must_use]
    pub fn new(room_id: &str, own: Recipient) -> Self {
        let mut bytes = Zeroizing::new([0_u8; 32]);
        // `UnwrapErr` panics if the OS has no entropy, as for the call keys.
        rand::rand_core::UnwrapErr(rand::rngs::SysRng).fill_bytes(bytes.as_mut());
        let private = StaticSecret::from(*bytes);
        Self {
            room_id: room_id.to_owned(),
            own,
            public: PublicKey::from(&private),
            private,
            counter: 0,
            known: BTreeMap::new(),
        }
    }

    /// Our public key, for [`field`]. Only for messages that say whose it is, encrypted by Olm.
    #[must_use]
    pub fn public(&self) -> Value {
        STANDARD_NO_PAD.encode(self.public.as_bytes()).into()
    }

    /// The content of a message that only brings our public key.
    #[must_use]
    pub fn content(&self) -> Value {
        json!({ "room_id": self.room_id, field(): self.public() })
    }

    /// Keeps the public key that `content` has from `sender`, the Olm-authenticated device.
    /// Whether it had one.
    pub fn learn(&mut self, sender: &Recipient, content: &Value) -> bool {
        let Some(public) = content.get(field()).and_then(Value::as_str).and_then(read) else {
            return false;
        };
        if let Some(known) = self.known.get(sender)
            && known.public == public
        {
            return true;
        }
        if self.known.len() >= MOST_KNOWN && !self.known.contains_key(sender) {
            return false;
        }
        let Some(known) = self.meet(sender, public) else {
            return false;
        };
        self.known.insert(sender.clone(), known);
        true
    }

    fn meet(&self, who: &Recipient, public: PublicKey) -> Option<Known> {
        let shared = self.private.diffie_hellman(&public);
        // A public key chosen so that the secret is the same with everybody.
        if !shared.was_contributory() {
            return None;
        }
        let shared = Hkdf::<Sha256>::new(None, shared.as_bytes());
        let (us, them) = (
            End {
                who: &self.own,
                public: self.public,
            },
            End { who, public },
        );
        Some(Known {
            public,
            to_them: Way::new(&shared, &self.room_id, &us, &them)?,
            from_them: Way::new(&shared, &self.room_id, &them, &us)?,
            last: 0,
        })
    }

    /// Forgets the public key of `who`.
    pub fn forget(&mut self, who: &Recipient) {
        self.known.remove(who);
    }

    /// The packets that bring key `index` to those of `to` whose public key is known. None for a
    /// key of another length than ours have.
    pub fn seal(&mut self, index: u8, key: &CallKey, to: &[Recipient]) -> Vec<Vec<u8>> {
        if key.expose_bytes().len() != KEY_LEN {
            return Vec::new();
        }
        let to: Vec<&Recipient> = to.iter().filter(|who| self.known.contains_key(who)).collect();
        to.chunks(ENTRIES)
            .filter_map(|some| self.packet(index, key, some))
            .collect()
    }

    fn packet(&mut self, index: u8, key: &CallKey, to: &[&Recipient]) -> Option<Vec<u8>> {
        // A counter used twice would be a nonce used twice.
        self.counter = self.counter.checked_add(1)?;
        let mut header = Vec::with_capacity(HEADER_LEN);
        header.push(VERSION);
        header.extend_from_slice(self.public.as_bytes());
        header.extend_from_slice(&self.counter.to_be_bytes());
        header.push(index);
        let nonce = nonce_of(self.counter);
        let mut packet = header.clone();
        for who in to {
            let way = &self.known.get(who)?.to_them;
            let payload = Payload {
                msg: key.expose_bytes(),
                aad: &header,
            };
            packet.extend_from_slice(&way.name);
            packet.extend_from_slice(&way.cipher().encrypt(&nonce, payload).ok()?);
        }
        Some(packet)
    }

    /// Whose key `packet` has for this device, its index and the key. `None` for one that has
    /// none, was opened before, or is not what it seems.
    pub fn open(&mut self, packet: &[u8]) -> Option<(Recipient, u8, CallKey)> {
        let (header, entries) = packet.split_at_checked(HEADER_LEN)?;
        let (version, rest) = header.split_first()?;
        let (public, rest) = rest.split_first_chunk::<PUBLIC_LEN>()?;
        let (counter, index) = rest.split_first_chunk::<COUNTER_LEN>()?;
        let (&[index], VERSION) = (index, *version) else {
            return None;
        };
        let counter = u64::from_be_bytes(*counter);
        // Anybody can say that somebody else's public key is theirs, so all who do are tried.
        // Only what its true owner made opens, and only as theirs.
        self.known
            .iter_mut()
            .filter(|(_, known)| known.public.as_bytes() == public && known.last < counter)
            .find_map(|(sender, known)| {
                let way = &known.from_them;
                let sealed = entries
                    .as_chunks::<ENTRY_LEN>()
                    .0
                    .iter()
                    .find_map(|entry| entry.strip_prefix(&way.name))?;
                let payload = Payload {
                    msg: sealed,
                    aad: header,
                };
                let key = way.cipher().decrypt(&nonce_of(counter), payload).ok()?;
                known.last = counter;
                Some((sender.clone(), index, CallKey::from_bytes(key)))
            })
    }
}

fn read(text: &str) -> Option<PublicKey> {
    let bytes = STANDARD_NO_PAD.decode(text).ok()?;
    Some(PublicKey::from(<[u8; PUBLIC_LEN]>::try_from(bytes).ok()?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    const ROOM: &str = "!call:example.org";

    fn who(name: &str) -> Recipient {
        Recipient::new(&format!("@{name}:example.org"), "PHONE")
    }

    fn device(name: &str) -> QuickKeys {
        QuickKeys::new(ROOM, who(name))
    }

    fn key(byte: u8) -> CallKey {
        CallKey::from_bytes(vec![byte; KEY_LEN])
    }

    /// Both learn the other's public key.
    fn meet(a: &mut QuickKeys, b: &mut QuickKeys) {
        assert!(a.learn(&b.own.clone(), &b.content()));
        assert!(b.learn(&a.own.clone(), &a.content()));
    }

    fn opened(device: &mut QuickKeys, packet: &[u8]) -> Option<(Recipient, u8, Vec<u8>)> {
        device
            .open(packet)
            .map(|(from, index, key)| (from, index, key.expose_bytes().to_vec()))
    }

    #[test]
    fn everybody_a_key_is_for_opens_it_and_nobody_else() {
        let (mut alice, mut bob, mut carol) = (device("alice"), device("bob"), device("carol"));
        let mut left = device("dave");
        for other in [&mut bob, &mut carol, &mut left] {
            meet(&mut alice, other);
        }

        let packets = alice.seal(7, &key(1), &[who("bob"), who("carol"), who("stranger")]);

        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].len(), HEADER_LEN + 2 * ENTRY_LEN);
        let expected = Some((who("alice"), 7, vec![1; KEY_LEN]));
        assert_eq!(opened(&mut bob, &packets[0]), expected);
        assert_eq!(opened(&mut carol, &packets[0]), expected);
        assert_eq!(opened(&mut left, &packets[0]), None);
        assert_eq!(opened(&mut alice, &packets[0]), None);
        assert!(alice.seal(7, &key(1), &[who("stranger")]).is_empty());
    }

    #[test]
    fn a_packet_opens_once_and_an_older_one_not_any_more() {
        let (mut alice, mut bob) = (device("alice"), device("bob"));
        meet(&mut alice, &mut bob);
        let old = alice.seal(1, &key(1), &[who("bob")]).remove(0);
        let new = alice.seal(2, &key(2), &[who("bob")]).remove(0);

        assert!(opened(&mut bob, &new).is_some());
        assert_eq!(opened(&mut bob, &new), None);
        assert_eq!(opened(&mut bob, &old), None);
        // Being told the same public key again changes nothing about that.
        assert!(bob.learn(&who("alice"), &alice.content()));
        assert_eq!(opened(&mut bob, &new), None);
    }

    #[test]
    fn a_packet_that_was_changed_or_is_for_another_room_does_not_open() {
        let (mut alice, mut bob) = (device("alice"), device("bob"));
        meet(&mut alice, &mut bob);
        let packet = alice.seal(1, &key(1), &[who("bob")]).remove(0);
        for at in 0..packet.len() {
            let mut changed = packet.clone();
            changed[at] ^= 1;
            assert_eq!(opened(&mut bob, &changed), None, "{at}");
        }
        for short in 0..packet.len() {
            assert_eq!(opened(&mut bob, &packet[..short]), None);
        }
        bob.room_id = "!other:example.org".to_owned();
        bob.forget(&who("alice"));
        assert!(bob.learn(&who("alice"), &alice.content()));
        assert_eq!(opened(&mut bob, &packet), None);
        bob.room_id = ROOM.to_owned();
        bob.forget(&who("alice"));
        assert!(bob.learn(&who("alice"), &alice.content()));
        assert!(opened(&mut bob, &packet).is_some());
    }

    #[test]
    fn whoever_claims_the_public_key_of_another_neither_speaks_for_them_nor_stops_them() {
        let (mut alice, mut bob) = (device("alice"), device("bob"));
        meet(&mut alice, &mut bob);
        assert!(bob.learn(&who("a mallory"), &alice.content()));

        let packet = alice.seal(1, &key(1), &[who("bob")]).remove(0);

        assert_eq!(
            opened(&mut bob, &packet),
            Some((who("alice"), 1, vec![1; KEY_LEN]))
        );
    }

    #[test]
    fn many_people_take_more_than_one_packet_and_each_is_small() {
        let mut alice = device("alice");
        let mut people: Vec<QuickKeys> = (0..700).map(|n| device(&format!("p{n}"))).collect();
        for one in &mut people {
            meet(&mut alice, one);
        }
        let to: Vec<Recipient> = people.iter().map(|one| one.own.clone()).collect();

        let packets = alice.seal(3, &key(3), &to);

        assert_eq!(packets.len(), 3);
        assert!(packets.iter().all(|packet| packet.len() < 15_000));
        for one in &mut people {
            let found = packets.iter().filter(|packet| opened(one, packet).is_some());
            assert_eq!(found.count(), 1);
        }
    }

    #[test]
    fn what_is_malformed_or_forgotten_opens_nothing() {
        let (mut alice, mut bob) = (device("alice"), device("bob"));
        let none_shared = STANDARD_NO_PAD.encode([0; PUBLIC_LEN]);
        for public in [json!(1), json!(""), json!("AAAA"), json!(none_shared)] {
            assert!(!bob.learn(&who("alice"), &json!({ field(): public })));
        }
        assert!(!bob.learn(&who("alice"), &json!({})));
        meet(&mut alice, &mut bob);
        assert!(alice.seal(1, &CallKey::from_bytes(vec![1; 32]), &[who("bob")]).is_empty());
        let packet = alice.seal(1, &key(1), &[who("bob")]).remove(0);
        bob.forget(&who("alice"));
        assert_eq!(opened(&mut bob, &packet), None);
        alice.forget(&who("bob"));
        assert!(alice.seal(1, &key(1), &[who("bob")]).is_empty());
    }

    #[test]
    fn nothing_secret_is_shown() {
        assert_eq!(format!("{:?}", device("alice")), "QuickKeys { known: 0, .. }");
    }
}
