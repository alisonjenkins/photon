//! Reads text aloud with Speech Dispatcher, the speech service of Linux and BSD desktops.
//!
//! It is spoken to in its own protocol (SSIP) over its socket, so no C library is linked and
//! the text is on no command line, where other users could read it. The voice, speed and
//! language are those the user chose for the service. The connection lasts as long as one
//! reading, on a thread that ends with it, so nothing runs while nothing is read.

use std::io::{BufRead, BufReader, Error, ErrorKind, Result, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_platform::speech::{Speech, SpeechEnded, SpeechError};

/// How long the service may take to answer a request.
const PATIENCE: Duration = Duration::from_secs(5);

const STOP: &[u8] = b"CANCEL self\r\nQUIT\r\n";

/// What is being read.
#[derive(Debug, Default)]
struct Turn {
    /// Bumped by each reading and each stop, so an older reading knows it is over.
    number: u64,
    /// The connection to stop it over, once the service has the text.
    speaking: Option<UnixStream>,
}

/// The desktop's Speech Dispatcher.
#[derive(Debug, Clone, Default)]
pub struct SpeechDispatcher {
    turn: Arc<Mutex<Turn>>,
    /// The service's socket; `None` for where the desktop keeps it.
    socket: Option<PathBuf>,
}

impl SpeechDispatcher {
    /// The service listening at `socket`, which is not started when it is not there.
    #[must_use]
    pub fn at(socket: PathBuf) -> Self {
        Self {
            socket: Some(socket),
            ..Self::default()
        }
    }

    fn turn(&self) -> MutexGuard<'_, Turn> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// End the reading there is; the number of the turn that follows it.
    fn next_turn(&self) -> u64 {
        let mut turn = self.turn();
        turn.number = turn.number.wrapping_add(1);
        let number = turn.number;
        let speaking = turn.speaking.take();
        drop(turn);
        if let Some(mut speaking) = speaking
            && let Err(error) = speaking.write_all(STOP)
        {
            tracing::debug!(%error, "speech service gone before it was told to stop");
        }
        number
    }

    fn connect(&self) -> Result<UnixStream> {
        if let Some(socket) = &self.socket {
            return UnixStream::connect(socket);
        }
        let socket = desktop_socket().ok_or(ErrorKind::NotFound)?;
        UnixStream::connect(&socket).or_else(|_| start_service(&socket))
    }

    /// Read `text` as turn `number`, until it is read or stopped.
    fn read(&self, number: u64, text: &str) -> std::result::Result<(), SpeechError> {
        let stream = self.connect().map_err(|error| {
            tracing::warn!(%error, "no speech service");
            SpeechError::NoService
        })?;
        self.speak(number, stream, text).map_err(|error| {
            tracing::warn!(%error, "speech service failed");
            SpeechError::Failed
        })
    }

    fn speak(&self, number: u64, mut stream: UnixStream, text: &str) -> Result<()> {
        stream.set_read_timeout(Some(PATIENCE))?;
        let mut answers = BufReader::new(stream.try_clone()?);
        for request in [
            "SET self CLIENT_NAME user:photon:read-aloud",
            "SET self NOTIFICATION END on",
            "SET self NOTIFICATION CANCEL on",
            "SPEAK",
        ] {
            stream.write_all(format!("{request}\r\n").as_bytes())?;
            accepted(&answer(&mut answers)?)?;
        }
        stream.write_all(as_data(text).as_bytes())?;
        accepted(&answer(&mut answers)?)?;
        // A long text takes as long as it takes; stopping it is an answer too.
        stream.set_read_timeout(None)?;
        let mut turn = self.turn();
        let stopped = turn.number != number;
        if !stopped {
            turn.speaking = Some(stream.try_clone()?);
        }
        drop(turn);
        if stopped {
            return stream.write_all(STOP);
        }
        loop {
            match answer(&mut answers) {
                // END, or CANCELED: by a stop, or by another program with something urgent.
                Ok(code) if matches!(&*code, "702" | "703") => break,
                Ok(_) => {}
                // Told to stop, it hangs up without a word about what it read.
                Err(_) if self.turn().number != number => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        let mut turn = self.turn();
        if turn.number == number {
            turn.speaking = None;
        }
        drop(turn);
        // The reading is over, whether or not the service hears that Photon leaves.
        let _ = stream.write_all(b"QUIT\r\n");
        Ok(())
    }
}

impl Speech for SpeechDispatcher {
    fn say(&self, text: String, ended: SpeechEnded) {
        let number = self.next_turn();
        let service = self.clone();
        let spawned = std::thread::Builder::new()
            .name("read-aloud".to_owned())
            .spawn(move || ended(service.read(number, &text)));
        if let Err(error) = spawned {
            tracing::warn!(%error, "nothing read aloud: no thread for it");
        }
    }

    fn stop(&self) {
        self.next_turn();
    }
}

/// Where the desktop's service listens.
fn desktop_socket() -> Option<PathBuf> {
    let named = std::env::var("SPEECHD_ADDRESS").ok();
    if let Some(path) = named.as_deref().and_then(|at| at.strip_prefix("unix_socket:")) {
        return Some(PathBuf::from(path));
    }
    let run = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(Path::new(&run).join("speech-dispatcher/speechd.sock"))
}

/// Start the service, which ends by itself some time after it was last used.
fn start_service(socket: &Path) -> Result<UnixStream> {
    let started = Command::new("speech-dispatcher").arg("--spawn").output()?;
    tracing::info!(ok = started.status.success(), "started the speech service");
    UnixStream::connect(socket)
}

/// The code of the next answer: `225-1`, `225 OK MESSAGE QUEUED` is one answer in two lines.
fn answer(answers: &mut impl BufRead) -> Result<String> {
    loop {
        let mut line = String::new();
        if answers.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if let Some((code, _)) = line.split_at_checked(3)
            && line.as_bytes().get(3) != Some(&b'-')
        {
            return Ok(code.to_owned());
        }
    }
}

fn accepted(code: &str) -> Result<()> {
    if code.starts_with('2') {
        Ok(())
    } else {
        Err(Error::other(format!("speech service answered {code}")))
    }
}

/// `text` as the service takes it: a line with only a dot ends it, so a line of its own that
/// starts with a dot gets another.
fn as_data(text: &str) -> String {
    let mut data = String::with_capacity(text.len().saturating_add(16));
    for line in text.split(['\n', '\r']) {
        if line.starts_with('.') {
            data.push('.');
        }
        data.extend(line.chars().filter(|shown| !shown.is_control()));
        data.push_str("\r\n");
    }
    data.push_str(".\r\n");
    data
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    /// A service that says it has read what it is given, or only when it is told to stop. What
    /// it is given comes out of the receiver.
    fn service(name: &str, reads_on: bool) -> (SpeechDispatcher, Receiver<String>) {
        let dir = std::env::temp_dir().join(format!("photon-speech-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("speechd.sock");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (given, heard) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut data = false;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap();
                    given.send(line.clone()).unwrap();
                    let said = match &*line {
                        "." if reads_on => "225-1\r\n225 OK MESSAGE QUEUED\r\n",
                        "." => "225-1\r\n225 OK MESSAGE QUEUED\r\n702-1\r\n702-1\r\n702 END\r\n",
                        _ if data => "",
                        "SPEAK" => "230 OK RECEIVING DATA\r\n",
                        // The real one hangs up before it says 703.
                        "CANCEL self" => "213 OK CANCELED\r\n",
                        "QUIT" => break,
                        _ => "208 OK\r\n",
                    };
                    data = line == "SPEAK" || (data && line != ".");
                    if stream.write_all(said.as_bytes()).is_err() {
                        break;
                    }
                }
            }
        });
        (SpeechDispatcher::at(socket), heard)
    }

    fn say(voice: &SpeechDispatcher, text: &str) -> Receiver<std::result::Result<(), SpeechError>> {
        let (ended, end) = channel();
        let tell = Box::new(move |how| ended.send(how).unwrap());
        voice.say(text.to_owned(), tell);
        end
    }

    fn within<T>(received: &Receiver<T>) -> T {
        received.recv_timeout(Duration::from_secs(10)).expect("nothing in time")
    }

    #[test]
    fn the_text_is_read_to_its_end() {
        let (voice, heard) = service("end", false);
        assert_eq!(within(&say(&voice, "Hello\n. there")), Ok(()));
        let lines: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok()).collect();
        let text = lines.iter().skip_while(|line| *line != "SPEAK").skip(1).take(3);
        assert!(text.eq(["Hello", ".. there", "."]), "{lines:?}");
    }

    #[test]
    fn stopping_ends_the_reading() {
        let (voice, heard) = service("stop", true);
        let end = say(&voice, "Hello");
        while within(&heard) != "." {}
        voice.stop();
        assert_eq!(within(&end), Ok(()));
        while within(&heard) != "CANCEL self" {}
    }

    #[test]
    fn a_desktop_without_the_service_is_said() {
        let voice = SpeechDispatcher::at(PathBuf::from("/nonexistent/speechd.sock"));
        assert_eq!(within(&say(&voice, "Hello")), Err(SpeechError::NoService));
    }

    #[test]
    fn a_line_with_only_a_dot_does_not_end_the_text() {
        assert_eq!(as_data("a\n.\nb\u{7}"), "a\r\n..\r\nb\r\n.\r\n");
    }
}
