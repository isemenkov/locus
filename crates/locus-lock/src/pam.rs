//! The few functions of libpam a password check needs, and the only
//! `unsafe` code of this crate.
//!
//! A [`Transaction`] keeps the [`Converse`] it talks through behind a raw
//! pointer that libpam hands back to `conversation`. libpam calls it only
//! inside `pam_authenticate` and `pam_setcred`, on the calling thread, so
//! while one of them runs nothing else touches the pointer.

#![expect(unsafe_code, reason = "libpam is a C library")]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr::{self, NonNull};

use locus_prompt::secret::Secret;
use tracing::debug;

const SUCCESS: c_int = 0;
const PERM_DENIED: c_int = 6;
const AUTH_ERR: c_int = 7;
const USER_UNKNOWN: c_int = 10;
const MAXTRIES: c_int = 11;
const BUF_ERR: c_int = 5;
const CONV_ERR: c_int = 19;

const PROMPT_ECHO_OFF: c_int = 1;
const PROMPT_ECHO_ON: c_int = 2;
const ERROR_MSG: c_int = 3;
const TEXT_INFO: c_int = 4;

const REFRESH_CRED: c_int = 0x10;
const MAX_MESSAGES: usize = 32;

/// The services `/etc/pam.d` may hold for this program, best first.
const SERVICE: &str = "locus-lock";
const FALLBACK: &str = "login";

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    /// Unused by libpam, always 0.
    code: c_int,
}

type ConvFn =
    unsafe extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conv {
    call: ConvFn,
    data: *mut c_void,
}

/// libpam's `pam_handle_t`.
#[repr(C)]
struct Handle {
    _opaque: [u8; 0],
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const Conv,
        handle: *mut *mut Handle,
    ) -> c_int;
    fn pam_start_confdir(
        service: *const c_char,
        user: *const c_char,
        conv: *const Conv,
        confdir: *const c_char,
        handle: *mut *mut Handle,
    ) -> c_int;
    fn pam_end(handle: *mut Handle, status: c_int) -> c_int;
    fn pam_authenticate(handle: *mut Handle, flags: c_int) -> c_int;
    fn pam_setcred(handle: *mut Handle, flags: c_int) -> c_int;
    fn pam_strerror(handle: *mut Handle, status: c_int) -> *const c_char;
}

unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(memory: *mut c_void);
}

/// The user's side of a check.
pub trait Converse {
    /// Answers a question; `None` gives the attempt up.
    fn ask(&mut self, prompt: &str) -> Option<Secret>;
    fn info(&mut self, text: &str);
    fn error(&mut self, text: &str);
}

/// How an attempt ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// PAM refused the user.
    Denied,
    /// PAM could not tell; its reason.
    Failed(String),
}

/// `locus-lock` when the administrator wrote rules for it, else `login`,
/// whose rules every system has. A service without a file would get the
/// rules of `other`, which refuse everybody.
#[must_use]
pub fn service(directory: &Path) -> &'static str {
    if directory.join(SERVICE).is_file() {
        SERVICE
    } else {
        FALLBACK
    }
}

struct Talk<'a> {
    converse: &'a mut dyn Converse,
}

/// One PAM transaction for one user.
pub struct Transaction<'a> {
    handle: NonNull<Handle>,
    talk: *mut Talk<'a>,
    status: c_int,
}

impl std::fmt::Debug for Transaction<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transaction")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl<'a> Transaction<'a> {
    /// Loads the rules of `service`, from `confdir` instead of the
    /// system's directories when given.
    ///
    /// # Errors
    ///
    /// libpam's reason when it cannot use them.
    pub fn start(
        service: &str,
        user: &str,
        confdir: Option<&Path>,
        converse: &'a mut dyn Converse,
    ) -> Result<Self, String> {
        let text = |text: &[u8]| CString::new(text).map_err(|err| err.to_string());
        let (service, user) = (text(service.as_bytes())?, text(user.as_bytes())?);
        let confdir = confdir
            .map(|dir| text(dir.as_os_str().as_encoded_bytes()))
            .transpose()?;
        let talk = Box::into_raw(Box::new(Talk { converse }));
        let conv = Conv {
            call: conversation,
            data: talk.cast(),
        };
        let mut handle = ptr::null_mut();
        // SAFETY: the strings and `conv` live through the call and libpam
        // copies them; `talk` lives until `drop`, after the last call.
        let status = unsafe {
            match &confdir {
                Some(dir) => pam_start_confdir(
                    service.as_ptr(),
                    user.as_ptr(),
                    &raw const conv,
                    dir.as_ptr(),
                    &raw mut handle,
                ),
                None => pam_start(
                    service.as_ptr(),
                    user.as_ptr(),
                    &raw const conv,
                    &raw mut handle,
                ),
            }
        };
        match NonNull::new(handle) {
            Some(handle) if status == SUCCESS => Ok(Self {
                handle,
                talk,
                status,
            }),
            _ => {
                // SAFETY: `talk` came from `Box::into_raw` and, without a
                // transaction, nothing else has it.
                drop(unsafe { Box::from_raw(talk) });
                Err(reason(status))
            }
        }
    }

    /// Checks the user, asking what the rules want to know. Once accepted,
    /// the user's credentials (a Kerberos ticket) are renewed too.
    pub fn authenticate(&mut self) -> Outcome {
        // SAFETY: the handle is a live transaction of this thread.
        self.status = unsafe { pam_authenticate(self.handle.as_ptr(), 0) };
        match self.status {
            SUCCESS => {
                // SAFETY: as above.
                let renewed = unsafe { pam_setcred(self.handle.as_ptr(), REFRESH_CRED) };
                if renewed != SUCCESS {
                    debug!(reason = reason(renewed), "credentials not renewed");
                }
                Outcome::Accepted
            }
            AUTH_ERR | PERM_DENIED | USER_UNKNOWN | MAXTRIES => Outcome::Denied,
            status => Outcome::Failed(reason(status)),
        }
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        // SAFETY: the handle is live and not used after this; `talk` came
        // from `Box::into_raw` and libpam forgot it with the handle.
        unsafe {
            pam_end(self.handle.as_ptr(), self.status);
            drop(Box::from_raw(self.talk));
        }
    }
}

/// libpam's text for `status`.
fn reason(status: c_int) -> String {
    // SAFETY: Linux-PAM ignores the handle and returns a static string.
    let text = unsafe {
        let text = pam_strerror(ptr::null_mut(), status);
        (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
    };
    text.unwrap_or_else(|| format!("PAM error {status}"))
}

/// What libpam calls with questions and messages.
///
/// # Safety
///
/// Only for libpam, with the `data` of [`Transaction::start`].
unsafe extern "C" fn conversation(
    count: c_int,
    messages: *mut *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    let count = usize::try_from(count).unwrap_or(0);
    if !(1..=MAX_MESSAGES).contains(&count)
        || messages.is_null()
        || responses.is_null()
        || data.is_null()
    {
        return CONV_ERR;
    }
    // SAFETY: `calloc` memory, which libpam or the module frees; zeros are
    // valid empty responses.
    let replies = unsafe { calloc(count, size_of::<Response>()) }.cast::<Response>();
    if replies.is_null() {
        return BUF_ERR;
    }
    // A panic must not unwind into C.
    let status = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `data` is the `Talk` of the transaction, alive and used
        // by nobody else while libpam runs; `messages` has `count` entries
        // and `replies` room for as many.
        unsafe {
            let talk = &mut *data.cast::<Talk<'_>>();
            for i in 0..count {
                let status = exchange(talk, *messages.add(i), &mut *replies.add(i));
                if status != SUCCESS {
                    return status;
                }
            }
        }
        SUCCESS
    }))
    .unwrap_or(CONV_ERR);
    // SAFETY: `replies` is the array made above; on failure libpam never
    // sees it, so the answers in it are wiped and freed here.
    unsafe {
        if status == SUCCESS {
            *responses = replies;
        } else {
            for i in 0..count {
                discard((*replies.add(i)).text);
            }
            free(replies.cast());
        }
    }
    status
}

/// Passes one message on and stores the answer of a question.
///
/// # Safety
///
/// `message` is null or a valid message with a null or C string text.
unsafe fn exchange(talk: &mut Talk<'_>, message: *const Message, reply: &mut Response) -> c_int {
    if message.is_null() {
        return CONV_ERR;
    }
    // SAFETY: checked non-null; the caller vouches for the rest.
    let (style, text) = unsafe {
        let Message { style, text } = &*message;
        let text = if text.is_null() {
            String::new()
        } else {
            CStr::from_ptr(*text).to_string_lossy().into_owned()
        };
        (*style, text)
    };
    match style {
        PROMPT_ECHO_OFF | PROMPT_ECHO_ON => {
            let Some(secret) = talk.converse.ask(&text) else {
                return CONV_ERR;
            };
            let answer = secret.expose();
            if answer.contains(&0) {
                return CONV_ERR;
            }
            // SAFETY: a fresh zeroed block one byte longer than the answer,
            // so it ends in a NUL.
            unsafe {
                let copy = calloc(answer.len() + 1, 1).cast::<u8>();
                if copy.is_null() {
                    return BUF_ERR;
                }
                ptr::copy_nonoverlapping(answer.as_ptr(), copy, answer.len());
                reply.text = copy.cast();
            }
        }
        TEXT_INFO => talk.converse.info(&text),
        ERROR_MSG => talk.converse.error(&text),
        _ => return CONV_ERR,
    }
    SUCCESS
}

/// Wipes and frees an answer libpam will not get.
///
/// # Safety
///
/// `text` is null or a C string from `calloc` nobody else uses.
unsafe fn discard(text: *mut c_char) {
    if text.is_null() {
        return;
    }
    // SAFETY: the caller vouches for the block; the writes are volatile so
    // they are kept although it is freed next.
    unsafe {
        let mut at = text;
        while at.read() != 0 {
            at.write_volatile(0);
            at = at.add(1);
        }
        free(text.cast());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[derive(Clone, Copy)]
    enum Act {
        Answer(&'static str),
        GiveUp,
        Panic,
    }

    struct Script {
        answers: Vec<Act>,
        seen: Vec<String>,
    }

    impl Converse for Script {
        fn ask(&mut self, prompt: &str) -> Option<Secret> {
            self.seen.push(format!("ask {prompt}"));
            match self.answers.remove(0) {
                Act::Answer(answer) => {
                    let mut secret = Secret::new();
                    assert!(secret.push_str(answer));
                    Some(secret)
                }
                Act::GiveUp => None,
                Act::Panic => panic!("planned"),
            }
        }

        fn info(&mut self, text: &str) {
            self.seen.push(format!("info {text}"));
        }

        fn error(&mut self, text: &str) {
            self.seen.push(format!("error {text}"));
        }
    }

    /// Calls [`conversation`] as libpam does; the answers on success.
    fn call(script: &mut Script, messages: &[(c_int, &CStr)]) -> Result<Vec<String>, c_int> {
        let messages: Vec<Message> = messages
            .iter()
            .map(|(style, text)| Message {
                style: *style,
                text: text.as_ptr(),
            })
            .collect();
        let mut pointers: Vec<*const Message> = messages.iter().map(ptr::from_ref).collect();
        let mut responses = ptr::null_mut();
        let mut talk = Talk { converse: script };
        // SAFETY: every pointer is to a live local; the responses are read
        // and freed as libpam does.
        unsafe {
            let status = conversation(
                c_int::try_from(messages.len()).unwrap(),
                pointers.as_mut_ptr(),
                &raw mut responses,
                (&raw mut talk).cast(),
            );
            if status != SUCCESS {
                assert!(responses.is_null(), "no answers on failure");
                return Err(status);
            }
            let answers = (0..messages.len())
                .map(|i| {
                    let text = (*responses.add(i)).text;
                    if text.is_null() {
                        return String::new();
                    }
                    let answer = CStr::from_ptr(text).to_str().unwrap().to_owned();
                    discard(text);
                    answer
                })
                .collect();
            free(responses.cast());
            Ok(answers)
        }
    }

    #[test]
    fn a_conversation_answers_questions_and_passes_messages_on() {
        let mut script = Script {
            answers: vec![Act::Answer("pä"), Act::Answer("")],
            seen: Vec::new(),
        };
        let answers = call(
            &mut script,
            &[
                (TEXT_INFO, c"hello"),
                (PROMPT_ECHO_OFF, c"Password: "),
                (ERROR_MSG, c"careful"),
                (PROMPT_ECHO_ON, c"Code: "),
            ],
        );
        assert_eq!(answers.unwrap(), ["", "pä", "", ""]);
        assert_eq!(
            script.seen,
            [
                "info hello",
                "ask Password: ",
                "error careful",
                "ask Code: "
            ]
        );
    }

    #[test]
    fn giving_up_a_panic_and_an_unknown_message_fail_the_conversation() {
        for second in [Act::GiveUp, Act::Panic, Act::Answer("a\0b")] {
            let mut script = Script {
                answers: vec![Act::Answer("first"), second],
                seen: Vec::new(),
            };
            let result = call(
                &mut script,
                &[(PROMPT_ECHO_OFF, c"one"), (PROMPT_ECHO_OFF, c"two")],
            );
            assert_eq!(result, Err(CONV_ERR));
        }
        let mut script = Script {
            answers: Vec::new(),
            seen: Vec::new(),
        };
        assert_eq!(call(&mut script, &[(7, c"binary")]), Err(CONV_ERR));
        assert_eq!(call(&mut script, &[]), Err(CONV_ERR));
    }
}
