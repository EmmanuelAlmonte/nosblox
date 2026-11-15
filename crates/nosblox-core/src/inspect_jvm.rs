//! Java class-file constant-pool analysis and its mapping table
//! (verification-and-tips.md 2.1).
//!
//! Only the constant pool is parsed. Entries are sized by tag (JVMS 4.4), and
//! only two paths are followed, with the tag checked at each step:
//! Class -> Utf8, and Methodref or InterfaceMethodref -> Class -> Utf8 plus
//! -> NameAndType -> Utf8. Bytes after the constant pool are never read.
use crate::inspect::{Capability, Leaf, Limits, Note, Reason, Status, be16, escape, slice};
use std::collections::BTreeSet;

/// A class reference whose whole internal name equals an entry.
pub const JVM_CLASSES: &[(&str, Capability)] = &[
    ("java/net/Socket", Capability::Network),
    ("java/net/ServerSocket", Capability::Network),
    ("java/net/DatagramSocket", Capability::Network),
    ("java/net/HttpURLConnection", Capability::Network),
    ("java/nio/channels/SocketChannel", Capability::Network),
    ("java/lang/ProcessBuilder", Capability::ProcessStart),
    ("java/net/URLClassLoader", Capability::DynamicCode),
];

/// A class reference whose internal name starts with an entry. Every entry
/// ends in `/`.
pub const JVM_PREFIXES: &[(&str, Capability)] = &[
    ("java/net/http/", Capability::Network),
    ("io/netty/", Capability::Network),
    ("javax/script/", Capability::DynamicCode),
    ("com/sun/jna/", Capability::NativeLibrary),
    ("java/lang/foreign/", Capability::NativeLibrary),
];

/// A method reference with exactly this class and this method name, any
/// descriptor.
pub const JVM_METHODS: &[(&str, &str, Capability)] = &[
    ("java/net/URL", "openConnection", Capability::Network),
    ("java/net/URL", "openStream", Capability::Network),
    ("java/lang/Runtime", "exec", Capability::ProcessStart),
    (
        "java/lang/ClassLoader",
        "defineClass",
        Capability::DynamicCode,
    ),
    (
        "java/lang/invoke/MethodHandles$Lookup",
        "defineClass",
        Capability::DynamicCode,
    ),
    ("sun/misc/Unsafe", "defineClass", Capability::DynamicCode),
    (
        "sun/misc/Unsafe",
        "defineAnonymousClass",
        Capability::DynamicCode,
    ),
    (
        "jdk/internal/misc/Unsafe",
        "defineClass",
        Capability::DynamicCode,
    ),
    (
        "jdk/internal/misc/Unsafe",
        "defineAnonymousClass",
        Capability::DynamicCode,
    ),
    ("java/lang/System", "load", Capability::NativeLibrary),
    ("java/lang/System", "loadLibrary", Capability::NativeLibrary),
    ("java/lang/Runtime", "load", Capability::NativeLibrary),
    (
        "java/lang/Runtime",
        "loadLibrary",
        Capability::NativeLibrary,
    ),
];

/// Note `uses-reflection`: any class reference under this prefix.
pub const JVM_REFLECTION_PREFIX: &str = "java/lang/reflect/";
/// Note `uses-reflection`: a method reference with exactly this class and name.
pub const JVM_REFLECTION_METHODS: &[(&str, &str)] = &[
    ("java/lang/Class", "forName"),
    ("java/lang/ClassLoader", "loadClass"),
];
/// Note `uses-reflection`: a method reference on this class whose method name
/// starts with this prefix (the one prefix rule on a method name).
pub const JVM_REFLECTION_LOOKUP_PREFIX: (&str, &str) =
    ("java/lang/invoke/MethodHandles$Lookup", "find");

/// `CAFEBABE` and a class-file major version of 45 or more is decided by
/// `inspect::detect`; this parser trusts neither.
#[derive(Clone, Copy)]
enum Entry {
    /// Not read, or the second slot of a Long or Double.
    Unusable,
    Utf8 {
        at: u64,
        len: u64,
    },
    Class {
        name: u16,
    },
    NameAndType {
        name: u16,
    },
    Method {
        class: u16,
        name_and_type: u16,
    },
    /// Sized only: nothing is followed from it.
    Other,
}

struct Pool<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry>,
    name_cut: usize,
}

impl<'a> Pool<'a> {
    fn entry(&self, index: u16) -> Option<Entry> {
        // An index past the entries read gives `None` here; index 0 and the
        // second slot of a Long or Double are `Unusable`, which no caller
        // accepts.
        self.entries.get(usize::from(index)).copied()
    }

    fn utf8(&self, index: u16) -> Option<&'a [u8]> {
        let Entry::Utf8 { at, len } = self.entry(index)? else {
            return None;
        };
        let name = slice(self.bytes, at, len)?;
        Some(name.get(..self.name_cut).unwrap_or(name))
    }

    fn class_name(&self, index: u16) -> Option<&'a [u8]> {
        let Entry::Class { name } = self.entry(index)? else {
            return None;
        };
        self.utf8(name)
    }

    fn method_name(&self, index: u16) -> Option<&'a [u8]> {
        let Entry::NameAndType { name } = self.entry(index)? else {
            return None;
        };
        self.utf8(name)
    }
}

/// Size every pool entry. Returns the entries read and whether the whole pool
/// was read; what was read before a failure is kept. The list grows as
/// entries are read, so its length is bounded by the file and not by the
/// count the file declares: a slot that was never read is past its end.
fn read_pool(bytes: &[u8]) -> (Vec<Entry>, bool) {
    let Some(count) = be16(bytes, 8).map(usize::from) else {
        return (Vec::new(), false);
    };
    if count == 0 {
        return (Vec::new(), false);
    }
    // Entries are numbered 1 to count-1; slot 0 is never valid.
    let mut entries = vec![Entry::Unusable];
    let mut at = 10u64;
    // Always `entries.len()`.
    let mut index = 1usize;
    while index < count {
        let Some(&[tag]) = slice(bytes, at, 1) else {
            return (entries, false);
        };
        let body = at + 1;
        let (entry, size, slots) = match tag {
            1 => {
                let Some(len) = be16(bytes, body).map(u64::from) else {
                    return (entries, false);
                };
                (Entry::Utf8 { at: body + 2, len }, 2 + len, 1)
            }
            3 | 4 => (Entry::Other, 4, 1),
            5 | 6 => (Entry::Other, 8, 2),
            7 => match be16(bytes, body) {
                Some(name) => (Entry::Class { name }, 2, 1),
                None => return (entries, false),
            },
            8 | 16 | 19 | 20 => (Entry::Other, 2, 1),
            10 | 11 => match (be16(bytes, body), be16(bytes, body + 2)) {
                (Some(class), Some(name_and_type)) => (
                    Entry::Method {
                        class,
                        name_and_type,
                    },
                    4,
                    1,
                ),
                _ => return (entries, false),
            },
            12 => match be16(bytes, body) {
                Some(name) => (Entry::NameAndType { name }, 4, 1),
                None => return (entries, false),
            },
            9 | 17 | 18 => (Entry::Other, 4, 1),
            15 => (Entry::Other, 3, 1),
            _ => return (entries, false),
        };
        // The entry, or a length it declares, must end inside the file, and a
        // Long or Double must leave room for its second slot.
        if slice(bytes, body, size).is_none() || index + slots > count {
            return (entries, false);
        }
        entries.push(entry);
        if slots == 2 {
            // The second slot of a Long or Double.
            entries.push(Entry::Unusable);
        }
        index += slots;
        at = body + size;
    }
    (entries, true)
}

/// Analyse a file already recognised as a class file.
pub(crate) fn analyse(bytes: &[u8], limits: &Limits) -> Leaf {
    let (entries, complete) = read_pool(bytes);
    let pool = Pool {
        bytes,
        entries,
        name_cut: limits.max_name_bytes,
    };
    let mut malformed = !complete;
    let mut classes: BTreeSet<&[u8]> = BTreeSet::new();
    let mut methods: BTreeSet<(&[u8], &[u8])> = BTreeSet::new();
    for entry in &pool.entries {
        match *entry {
            Entry::Class { name } => match pool.utf8(name) {
                Some(class) => {
                    classes.insert(class);
                }
                None => malformed = true,
            },
            Entry::Method {
                class,
                name_and_type,
            } => match (pool.class_name(class), pool.method_name(name_and_type)) {
                (Some(class), Some(method)) => {
                    methods.insert((class, method));
                }
                // A reference that fails a check is dropped.
                _ => malformed = true,
            },
            _ => {}
        }
    }
    let mut leaf = Leaf::new(if malformed {
        Status::Partial(Reason::Malformed)
    } else {
        Status::Full
    });
    for class in classes {
        let exact = JVM_CLASSES
            .iter()
            .filter(|(name, _)| name.as_bytes() == class);
        let prefixed = JVM_PREFIXES
            .iter()
            .filter(|(prefix, _)| class.starts_with(prefix.as_bytes()));
        for &(_, capability) in exact.chain(prefixed) {
            leaf.add(capability, escape(class));
        }
        if class.starts_with(JVM_REFLECTION_PREFIX.as_bytes()) {
            leaf.notes.insert(Note::UsesReflection);
        }
    }
    for (class, method) in methods {
        for &(_, _, capability) in JVM_METHODS
            .iter()
            .filter(|(c, m, _)| c.as_bytes() == class && m.as_bytes() == method)
        {
            leaf.add(capability, format!("{}.{}", escape(class), escape(method)));
        }
        let (lookup, find) = JVM_REFLECTION_LOOKUP_PREFIX;
        if JVM_REFLECTION_METHODS
            .iter()
            .any(|(c, m)| c.as_bytes() == class && m.as_bytes() == method)
            || (lookup.as_bytes() == class && method.starts_with(find.as_bytes()))
        {
            leaf.notes.insert(Note::UsesReflection);
        }
    }
    leaf
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review finding analyser-7: the pool list holds what was read, not what
    /// the count field declares.
    #[test]
    fn the_pool_list_is_sized_by_the_entries_read_not_by_the_declared_count() {
        // A ten-byte file that declares 65,535 pool slots and holds none.
        let empty = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 0x34, 0xff, 0xff];
        let (entries, complete) = read_pool(&empty);
        assert!(!complete);
        assert_eq!(entries.len(), 1);
        // One Class entry, a Long and a Utf8 are read before the file ends.
        let mut file = empty.to_vec();
        file.extend([7, 0, 4]);
        file.extend([5, 0, 0, 0, 0, 0, 0, 0, 9]);
        file.extend([1, 0, 1, b'a']);
        let (entries, complete) = read_pool(&file);
        assert!(!complete);
        assert_eq!(entries.len(), 5);
        assert!(matches!(entries[1], Entry::Class { name: 4 }));
        assert!(matches!(entries[2], Entry::Other));
        assert!(matches!(entries[3], Entry::Unusable));
        assert!(matches!(entries[4], Entry::Utf8 { at: 25, len: 1 }));
        let pool = Pool {
            bytes: &file,
            entries,
            name_cut: 256,
        };
        assert_eq!(pool.class_name(1), Some(&b"a"[..]));
        // Slot 0, the second slot of the Long and a slot that was never read.
        for index in [0, 3, 5, 0xfffe] {
            assert_eq!(pool.utf8(index), None, "{index}");
            assert_eq!(pool.class_name(index), None, "{index}");
        }
        // A whole pool is as long as its count.
        let whole = [
            0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 0x34, 0, 3, 7, 0, 2, 1, 0, 0,
        ];
        let (entries, complete) = read_pool(&whole);
        assert!(complete);
        assert_eq!(entries.len(), 3);
    }

    #[test]
    fn every_table_entry_is_shorter_than_the_name_cut() {
        let limit = Limits::default().max_name_bytes;
        assert!(JVM_CLASSES.iter().all(|(name, _)| name.len() < limit));
        assert!(
            JVM_PREFIXES
                .iter()
                .all(|(name, _)| name.len() < limit && name.ends_with('/'))
        );
        assert!(
            JVM_METHODS
                .iter()
                .all(|(class, method, _)| class.len() < limit && method.len() < limit)
        );
    }
}
