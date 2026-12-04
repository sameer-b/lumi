//! Coalesce rapid gallery changes while preserving one accepted write at a time.
use crate::bridge::{Bridge, Completed};
use serde_json::{Value, json};

struct Pending {
    generation: u64,
    face_id: String,
    options: Value,
}
#[derive(Default)]
pub struct ApplyQueue {
    generation: u64,
    desired: Option<Pending>,
    active: Option<(u64, u64)>,
}
pub struct Applied {
    pub superseded: bool,
    pub result: Result<Value, String>,
}

impl ApplyQueue {
    /// # Errors
    /// Returns an error only when the generation counter is exhausted.
    pub fn select(&mut self, face_id: &str, options: Value) -> Result<(), String> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("Face application generations exhausted.")?;
        self.generation = generation;
        self.desired = Some(Pending {
            generation,
            face_id: face_id.into(),
            options,
        });
        Ok(())
    }

    /// # Errors
    /// Returns a disconnected-worker or operation-submission error. The desired
    /// selection remains pending if it was not accepted by the worker.
    pub fn pump(&mut self, bridge: &mut Bridge) -> Result<Option<u64>, String> {
        if bridge.is_busy() || self.active.is_some() {
            return Ok(None);
        }
        let Some(pending) = self.desired.as_ref() else {
            return Ok(None);
        };
        let id = bridge.submit(
            "apply_face",
            json!({"face_id":pending.face_id,"options":pending.options}),
        )?;
        self.active = Some((id, pending.generation));
        self.desired = None;
        Ok(Some(id))
    }

    pub fn complete(&mut self, completed: Completed) -> Option<Applied> {
        let (id, generation) = self.active?;
        if id != completed.id {
            return None;
        }
        self.active = None;
        Some(Applied {
            superseded: generation != self.generation,
            result: completed.result,
        })
    }

    #[must_use]
    pub fn pending(&self) -> bool {
        self.active.is_some() || self.desired.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Transport;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};
    struct Fake {
        calls: Arc<Mutex<Vec<String>>>,
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }
    impl Transport for Fake {
        fn request(
            &mut self,
            _: &str,
            params: Value,
            _: &mut dyn FnMut(&str, &[Value]),
        ) -> Result<Value, String> {
            let first = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(params["face_id"].as_str().unwrap().into());
                calls.len() == 1
            };
            if first {
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
            }
            Ok(params)
        }
    }
    fn result(bridge: &Bridge) -> Completed {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = bridge.poll() {
                return result;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    #[test]
    fn rapid_changes_apply_first_and_latest_without_replaying_intermediate_faces() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (started, entered) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let mut bridge = Bridge::with_transport(
            Fake {
                calls: Arc::clone(&calls),
                started,
                release: blocked,
            },
            Arc::new(|| {}),
        )
        .unwrap();
        let mut queue = ApplyQueue::default();
        queue.select("first", json!({})).unwrap();
        queue.pump(&mut bridge).unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        queue.select("second", json!({})).unwrap();
        queue
            .select("third", json!({"frequency_unit":"GHz"}))
            .unwrap();
        assert_eq!(queue.pump(&mut bridge).unwrap(), None);
        release.send(()).unwrap();
        assert!(queue.complete(result(&bridge)).unwrap().superseded);
        queue.pump(&mut bridge).unwrap();
        let applied = queue.complete(result(&bridge)).unwrap();
        assert!(!applied.superseded);
        assert_eq!(applied.result.unwrap()["options"]["frequency_unit"], "GHz");
        assert_eq!(*calls.lock().unwrap(), ["first", "third"]);
        assert!(!queue.pending());
    }
}
