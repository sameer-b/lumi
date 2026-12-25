//! Absolute per-message deadline, including positive short writes and EINTR.
use std::{io, time::Duration};

pub(super) fn all(
    mut bytes: &[u8],
    timeout: Duration,
    mut elapsed: impl FnMut() -> Duration,
    mut send: impl FnMut(&[u8], Duration) -> io::Result<usize>,
) -> io::Result<()> {
    while !bytes.is_empty() {
        let remaining = timeout
            .checked_sub(elapsed())
            .filter(|value| !value.is_zero())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "Panel write exceeded its deadline")
            })?;
        match send(bytes, remaining) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Panel accepted no output bytes",
                ));
            }
            Ok(count) if count <= bytes.len() => bytes = &bytes[count..],
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Panel transport returned an invalid write length",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn steady_partial_writes_do_not_reset_the_overall_timeout() {
        let elapsed = Cell::new(Duration::ZERO);
        let mut budgets = Vec::new();
        let mut accepted = Vec::new();
        let result = all(
            b"abcde",
            Duration::from_secs(3),
            || elapsed.get(),
            |bytes, budget| {
                budgets.push(budget);
                accepted.push(bytes[0]);
                elapsed.set(elapsed.get() + Duration::from_secs(1));
                Ok(1)
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(accepted, b"abc");
        assert_eq!(
            budgets,
            vec![
                Duration::from_secs(3),
                Duration::from_secs(2),
                Duration::from_secs(1)
            ]
        );
    }
    #[test]
    fn interruptions_zero_writes_and_disconnects_cannot_replay_accepted_bytes() {
        let elapsed = Cell::new(Duration::ZERO);
        let mut attempts = 0;
        let result = all(
            b"abc",
            Duration::from_secs(2),
            || elapsed.get(),
            |bytes, _| {
                attempts += 1;
                elapsed.set(elapsed.get() + Duration::from_secs(1));
                if attempts == 1 {
                    assert_eq!(bytes, b"abc");
                    Ok(1)
                } else {
                    assert_eq!(bytes, b"bc");
                    Err(io::ErrorKind::Interrupted.into())
                }
            },
        );
        assert_eq!(attempts, 2);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            all(
                b"a",
                Duration::from_secs(1),
                || Duration::ZERO,
                |_, _| Ok(0)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::WriteZero
        );
        assert_eq!(
            all(
                b"a",
                Duration::from_secs(1),
                || Duration::ZERO,
                |_, _| Err(io::ErrorKind::BrokenPipe.into())
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::BrokenPipe
        );
        assert!(all(b"", Duration::ZERO, || panic!(), |_, _| panic!()).is_ok());
        assert_eq!(
            all(
                b"a",
                Duration::from_secs(1),
                || Duration::ZERO,
                |_, _| Ok(2)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
