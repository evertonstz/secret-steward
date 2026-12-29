//! The page's passkeys through the real service, with a Mac question that waits for the person as the window does.
//! The page plug and the core each have their own tests; this is the seam between them (D149, D154).
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex, mpsc};

use secret_steward::page::ServicePasskeys;
use steward_core::{
    plug::{Answer, Approver, AskError},
    question::Needs,
    request::Request,
    service::Service,
};
use steward_testkit::fakes::{FakeApprover, FakeClock, Reaction, ports};
use steward_web::Passkeys as _;

/// Says yes like the fake, but only once the test lets it: the time the person takes at the Mac.
#[derive(Debug)]
struct Waits {
    person: Arc<FakeApprover>,
    asked: Mutex<mpsc::Sender<String>>,
    answer: Mutex<mpsc::Receiver<()>>,
}

impl Approver for Waits {
    fn ask(&self, request: &Request, more: usize) -> Result<Answer, AskError> {
        self.asked
            .lock()
            .unwrap()
            .send(request.text().to_owned())
            .unwrap();
        self.answer
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| AskError::Timeout)?;
        self.person.ask(request, more)
    }
    fn strongest(&self) -> Needs {
        Needs::Touch
    }
}

#[test]
fn a_passkey_is_added_with_the_code_typed_while_the_mac_asks() {
    let person = Arc::new(FakeApprover::default());
    person.then([Reaction::Yes]);
    let (asked_tx, asked) = mpsc::channel();
    let (answer, answer_rx) = mpsc::channel();
    let mac = Arc::new(Waits {
        person,
        asked: Mutex::new(asked_tx),
        answer: Mutex::new(answer_rx),
    });
    let (mut p, _store) = ports(&FakeClock::at(1_000), mac.clone());
    p.page = None;
    let service = Arc::new(Service::new(p));
    let passkeys = Arc::new(ServicePasskeys::default());
    passkeys.join(&service);

    let typed = Arc::new(Mutex::new(None::<String>));
    let adding = {
        let (passkeys, typed) = (passkeys.clone(), typed.clone());
        std::thread::spawn(move || {
            passkeys.add("AQID", "BAUG", "today on http://localhost:1", &|shown| {
                typed.lock().unwrap().as_deref() == Some(shown)
            })
        })
    };
    let question = asked.recv().unwrap();
    let question: serde_json::Value = serde_json::from_str(&question).unwrap();
    let code = question["question"]["facts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["label"] == "Type on the page")
        .and_then(|f| f["text"].as_str())
        .unwrap()
        .to_owned();
    *typed.lock().unwrap() = Some(code);
    answer.send(()).unwrap();
    assert_eq!(adding.join().unwrap(), Ok(()));
    assert_eq!(passkeys.list().len(), 1);
}
