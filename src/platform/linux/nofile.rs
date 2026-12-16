//! The server's open-file soft limit on Linux.
//!
//! Every pane costs the server three descriptors (its PTY master and two pipes), so a server
//! started under systemd's default soft limit of 1024 cannot open a new pane at about 330 panes:
//! `tab.create` then fails with "Too many open files", and so does the API listener's `accept`.
//! systemd keeps the soft limit at 1024 for programs that still use `select(2)` and leaves the
//! hard limit high (524288 by default) for programs that raise their own soft limit. The server
//! does that here at start-up, to the same target the macOS server uses, capped at the hard limit.

const SERVER_NOFILE_LIMIT_TARGET: libc::rlim_t = 8192;

pub fn raise_server_nofile_limit() {
    match raise_nofile_limit(SERVER_NOFILE_LIMIT_TARGET) {
        Ok(None) => {}
        Ok(Some((previous, target))) => {
            tracing::info!(previous, target, "raised server file descriptor soft limit")
        }
        Err(err) => tracing::warn!(err = %err, "failed to raise server file descriptor limit"),
    }
}

fn raise_nofile_limit(
    target: libc::rlim_t,
) -> std::io::Result<Option<(libc::rlim_t, libc::rlim_t)>> {
    let mut limit = std::mem::MaybeUninit::<libc::rlimit>::uninit();
    // SAFETY: getrlimit fills the struct when it returns 0.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, limit.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    // SAFETY: getrlimit returned 0 above.
    let mut limit = unsafe { limit.assume_init() };
    let Some(target) = target_nofile_soft_limit(limit.rlim_cur, limit.rlim_max, target) else {
        return Ok(None);
    };

    let previous = limit.rlim_cur;
    limit.rlim_cur = target;
    // SAFETY: the struct is a valid rlimit whose soft value does not exceed its hard value.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(Some((previous, target)))
}

fn target_nofile_soft_limit(
    current: libc::rlim_t,
    hard: libc::rlim_t,
    target: libc::rlim_t,
) -> Option<libc::rlim_t> {
    let target = if hard == libc::RLIM_INFINITY {
        target
    } else {
        target.min(hard)
    };

    (current < target).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nofile() -> libc::rlimit {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit fills a valid struct.
        assert_eq!(
            unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) },
            0
        );
        limit
    }

    fn set_nofile(limit: &libc::rlimit) {
        // SAFETY: a valid rlimit; a soft value at or below the hard value needs no privilege.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, limit) }, 0);
    }

    #[test]
    fn nofile_target_raises_low_soft_limit_to_cap_when_hard_is_unlimited() {
        assert_eq!(
            target_nofile_soft_limit(1024, libc::RLIM_INFINITY, 8192),
            Some(8192)
        );
    }

    #[test]
    fn nofile_target_respects_finite_hard_limit() {
        assert_eq!(target_nofile_soft_limit(1024, 4096, 8192), Some(4096));
    }

    #[test]
    fn nofile_target_does_not_lower_existing_soft_limit() {
        assert_eq!(target_nofile_soft_limit(1_048_576, 1_048_576, 8192), None);
    }

    /// The server's own call, under systemd's default soft limit: without it the server keeps 1024
    /// and runs out at about 330 panes. The test lowers this process's soft limit to 1024 for the
    /// call (a login shell under systemd runs at 1024 too) and puts the original back.
    #[test]
    fn server_start_raises_systemd_default_soft_limit() {
        let original = nofile();
        if original.rlim_max != libc::RLIM_INFINITY && original.rlim_max <= 1024 {
            // A hard limit of 1024 or less leaves nothing to raise; the target tests above cover the cap.
            eprintln!(
                "skipped: hard NOFILE limit {} leaves nothing to raise",
                original.rlim_max
            );
            return;
        }
        set_nofile(&libc::rlimit {
            rlim_cur: 1024,
            rlim_max: original.rlim_max,
        });

        raise_server_nofile_limit();
        let raised = nofile();
        set_nofile(&original);

        let expected = if original.rlim_max == libc::RLIM_INFINITY {
            SERVER_NOFILE_LIMIT_TARGET
        } else {
            SERVER_NOFILE_LIMIT_TARGET.min(original.rlim_max)
        };
        assert_eq!(raised.rlim_cur, expected);
        assert_eq!(raised.rlim_max, original.rlim_max);
    }
}
