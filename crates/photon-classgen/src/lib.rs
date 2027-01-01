//! Writes the JVM class file for the Android service that keeps a call going while the
//! app is out of sight, with no Java or Kotlin source.
//! `com.alisonjenkins.photon.CallService` extends `Service`, loads `libmain.so` in
//! `<clinit>`, and hands each start to native code.
//!
//! The code has no branches, so class version 52 needs no `StackMapTable`.

use std::fmt;

/// Internal name of the generated class.
pub const CLASS_NAME: &str = "com/alisonjenkins/photon/CallService";
/// The native library `<clinit>` loads.
pub const LIBRARY: &str = "main";
/// The native method `onCreate` and `onStartCommand` call. Its JNI symbol is
/// `Java_com_alisonjenkins_photon_CallService_onStartNative`.
pub const START_HOOK: &str = "onStartNative";

const SUPERCLASS: &str = "android/app/Service";

const ACC_PUBLIC: u16 = 0x0001;
const ACC_PRIVATE: u16 = 0x0002;
const ACC_STATIC: u16 = 0x0008;
const ACC_SUPER: u16 = 0x0020;
const ACC_NATIVE: u16 = 0x0100;
const MAJOR_VERSION: u16 = 52;

const ALOAD_0: u8 = 0x2a;
const ACONST_NULL: u8 = 0x01;
const ARETURN: u8 = 0xb0;
/// `Service.START_NOT_STICKY`: without the app there is no call to come back to.
const START_NOT_STICKY: u8 = ICONST_2;
const ICONST_2: u8 = 0x05;
const IRETURN: u8 = 0xac;
const LDC_W: u8 = 0x13;
const INVOKESPECIAL: u8 = 0xb7;
const INVOKESTATIC: u8 = 0xb8;
const RETURN: u8 = 0xb1;

const TAG_UTF8: u8 = 1;
const TAG_STRING: u8 = 8;
const TAG_CLASS: u8 = 7;
const TAG_METHOD_REF: u8 = 10;
const TAG_NAME_AND_TYPE: u8 = 12;

/// Why a class could not be written.
#[derive(Debug, PartialEq, Eq)]
pub enum GenError {
    /// A count or length does not fit its field in the class file.
    TooLarge(&'static str),
}

impl fmt::Display for GenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(what) => write!(f, "{what} exceeds the class file limit"),
        }
    }
}

impl std::error::Error for GenError {}

/// The constant pool. Entries are deduplicated; index 1 is the first entry.
#[derive(Default)]
struct Pool {
    entries: Vec<Vec<u8>>,
}

impl Pool {
    fn add(&mut self, entry: Vec<u8>) -> Result<u16, GenError> {
        let found = self
            .entries
            .iter()
            .zip(1_usize..)
            .find(|(existing, _)| **existing == entry)
            .map(|(_, index)| index);
        let index = found.unwrap_or_else(|| {
            self.entries.push(entry);
            self.entries.len()
        });
        u16::try_from(index).map_err(|_| GenError::TooLarge("constant pool"))
    }

    fn indexed(&mut self, tag: u8, indices: &[u16]) -> Result<u16, GenError> {
        let mut entry = vec![tag];
        for index in indices {
            entry.extend_from_slice(&index.to_be_bytes());
        }
        self.add(entry)
    }

    fn utf8(&mut self, text: &str) -> Result<u16, GenError> {
        let len = u16::try_from(text.len()).map_err(|_| GenError::TooLarge("name"))?;
        let mut entry = vec![TAG_UTF8];
        entry.extend_from_slice(&len.to_be_bytes());
        entry.extend_from_slice(text.as_bytes());
        self.add(entry)
    }

    fn class(&mut self, name: &str) -> Result<u16, GenError> {
        let name = self.utf8(name)?;
        self.indexed(TAG_CLASS, &[name])
    }

    fn string(&mut self, text: &str) -> Result<u16, GenError> {
        let text = self.utf8(text)?;
        self.indexed(TAG_STRING, &[text])
    }

    fn method_ref(&mut self, class: &str, name: &str, descriptor: &str) -> Result<u16, GenError> {
        let class = self.class(class)?;
        let name = self.utf8(name)?;
        let descriptor = self.utf8(descriptor)?;
        let name_and_type = self.indexed(TAG_NAME_AND_TYPE, &[name, descriptor])?;
        self.indexed(TAG_METHOD_REF, &[class, name_and_type])
    }
}

/// One instruction that takes a constant pool index.
fn with_index(opcode: u8, index: u16) -> Vec<u8> {
    let mut code = vec![opcode];
    code.extend_from_slice(&index.to_be_bytes());
    code
}

struct MethodSpec {
    access: u16,
    name: &'static str,
    descriptor: &'static str,
    /// `(max_stack, max_locals, bytecode)`; `None` for a `native` method.
    code: Option<(u16, u16, Vec<u8>)>,
}

fn len_u32(n: usize) -> Result<u32, GenError> {
    u32::try_from(n).map_err(|_| GenError::TooLarge("method code"))
}

/// The methods of the class, with their constant pool references.
fn method_specs(pool: &mut Pool) -> Result<Vec<MethodSpec>, GenError> {
    let native_init = pool.method_ref(SUPERCLASS, "<init>", "()V")?;
    let hook = pool.method_ref(CLASS_NAME, START_HOOK, "()V")?;
    let load_library =
        pool.method_ref("java/lang/System", "loadLibrary", "(Ljava/lang/String;)V")?;
    let library = pool.string(LIBRARY)?;
    Ok(vec![
        MethodSpec {
            access: ACC_PUBLIC,
            name: "<init>",
            descriptor: "()V",
            code: Some((
                1,
                1,
                [
                    vec![ALOAD_0],
                    with_index(INVOKESPECIAL, native_init),
                    vec![RETURN],
                ]
                .concat(),
            )),
        },
        MethodSpec {
            access: ACC_PUBLIC,
            name: "onBind",
            descriptor: "(Landroid/content/Intent;)Landroid/os/IBinder;",
            code: Some((1, 2, vec![ACONST_NULL, ARETURN])),
        },
        // After the app dies in a call, Android makes the service again, with its notification,
        // and calls nothing but this. The hook then finds no call and stops it.
        MethodSpec {
            access: ACC_PUBLIC,
            name: "onCreate",
            descriptor: "()V",
            code: Some((
                1,
                1,
                [
                    vec![ALOAD_0],
                    with_index(INVOKESPECIAL, hook),
                    vec![RETURN],
                ]
                .concat(),
            )),
        },
        MethodSpec {
            access: ACC_PUBLIC,
            name: "onStartCommand",
            descriptor: "(Landroid/content/Intent;II)I",
            code: Some((
                1,
                4,
                [
                    vec![ALOAD_0],
                    with_index(INVOKESPECIAL, hook),
                    vec![START_NOT_STICKY, IRETURN],
                ]
                .concat(),
            )),
        },
        MethodSpec {
            access: ACC_PRIVATE | ACC_NATIVE,
            name: START_HOOK,
            descriptor: "()V",
            code: None,
        },
        MethodSpec {
            access: ACC_STATIC,
            name: "<clinit>",
            descriptor: "()V",
            code: Some((
                1,
                0,
                [
                    with_index(LDC_W, library),
                    with_index(INVOKESTATIC, load_library),
                    vec![RETURN],
                ]
                .concat(),
            )),
        },
    ])
}

/// Writes the class file bytes of `CLASS_NAME`.
///
/// # Errors
///
/// Fails only if a name or count does not fit the class file format.
pub fn generate() -> Result<Vec<u8>, GenError> {
    let mut pool = Pool::default();
    let this = pool.class(CLASS_NAME)?;
    let superclass = pool.class(SUPERCLASS)?;
    let code_name = pool.utf8("Code")?;
    let specs = method_specs(&mut pool)?;
    let mut methods = Vec::new();
    for spec in specs {
        let name = pool.utf8(spec.name)?;
        let descriptor = pool.utf8(spec.descriptor)?;
        methods.push((spec.access, name, descriptor, spec.code));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFE_BABE_u32.to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes());
    out.extend_from_slice(&MAJOR_VERSION.to_be_bytes());

    let pool_count = u16::try_from(pool.entries.len())
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or(GenError::TooLarge("constant pool"))?;
    out.extend_from_slice(&pool_count.to_be_bytes());
    for entry in &pool.entries {
        out.extend_from_slice(entry);
    }

    out.extend_from_slice(&(ACC_PUBLIC | ACC_SUPER).to_be_bytes());
    out.extend_from_slice(&this.to_be_bytes());
    out.extend_from_slice(&superclass.to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes()); // interfaces
    out.extend_from_slice(&0_u16.to_be_bytes()); // fields

    let method_count = u16::try_from(methods.len()).map_err(|_| GenError::TooLarge("methods"))?;
    out.extend_from_slice(&method_count.to_be_bytes());
    for (access, name, descriptor, code) in methods {
        write_method(&mut out, code_name, access, name, descriptor, code)?;
    }

    out.extend_from_slice(&0_u16.to_be_bytes()); // class attributes
    Ok(out)
}

fn write_method(
    out: &mut Vec<u8>,
    code_name: u16,
    access: u16,
    name: u16,
    descriptor: u16,
    code: Option<(u16, u16, Vec<u8>)>,
) -> Result<(), GenError> {
    out.extend_from_slice(&access.to_be_bytes());
    out.extend_from_slice(&name.to_be_bytes());
    out.extend_from_slice(&descriptor.to_be_bytes());
    let Some((max_stack, max_locals, code)) = code else {
        out.extend_from_slice(&0_u16.to_be_bytes());
        return Ok(());
    };
    out.extend_from_slice(&1_u16.to_be_bytes());
    // The Code attribute: max_stack, max_locals, the code, no exception table, no attributes.
    let attribute_len = len_u32(code.len())?
        .checked_add(12)
        .ok_or(GenError::TooLarge("method code"))?;
    out.extend_from_slice(&code_name.to_be_bytes());
    out.extend_from_slice(&attribute_len.to_be_bytes());
    out.extend_from_slice(&max_stack.to_be_bytes());
    out.extend_from_slice(&max_locals.to_be_bytes());
    out.extend_from_slice(&len_u32(code.len())?.to_be_bytes());
    out.extend_from_slice(&code);
    out.extend_from_slice(&0_u16.to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[test]
    fn writes_a_version_52_class_file() {
        let bytes = generate().expect("the class is generated");
        assert_eq!(bytes.get(..4), Some(&[0xca, 0xfe, 0xba, 0xbe][..]));
        assert_eq!(bytes.get(6..8), Some(&[0x00, 0x34][..]));
    }

    #[test]
    fn names_the_superclass_library_and_hook() {
        let bytes = generate().expect("the class is generated");
        for name in [
            CLASS_NAME,
            SUPERCLASS,
            LIBRARY,
            START_HOOK,
            "onBind",
            "onCreate",
            "onStartCommand",
            "loadLibrary",
        ] {
            assert!(contains(&bytes, name.as_bytes()), "missing {name}");
        }
    }

    #[test]
    fn generation_is_deterministic() {
        assert_eq!(
            generate().expect("the class is generated"),
            generate().expect("the class is generated")
        );
    }
}
