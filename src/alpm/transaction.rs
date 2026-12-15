use anyhow::Context;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// Pointer to the handle with an in-flight transaction. The signal handler
/// uses it to call `alpm_trans_interrupt`.
static ACTIVE: AtomicPtr<alpm::Alpm> = AtomicPtr::new(std::ptr::null_mut());
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub fn interrupt_active() -> bool {
    let ptr = ACTIVE.load(Ordering::SeqCst);
    if ptr.is_null() {
        return false;
    }
    // libalpm only accepts an interrupt while committing. If it rejects the
    // interrupt, let the handler exit instead of swallowing Ctrl-C.
    let interrupted = unsafe { (*ptr).trans_interrupt().is_ok() };
    if interrupted {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }
    interrupted
}

/// RAII guard for an initialized libalpm transaction. Releases the transaction
/// and clears lock ownership on drop unless `finish` was already called.
pub struct TransactionGuard<'a> {
    handle: &'a mut alpm::Alpm,
    active: bool,
}

impl<'a> TransactionGuard<'a> {
    pub fn handle(&self) -> &alpm::Alpm {
        self.handle
    }

    pub fn handle_mut(&mut self) -> &mut alpm::Alpm {
        self.handle
    }

    pub fn begin_commit(&mut self) {
        begin_commit(self.handle);
    }

    pub fn finish(mut self) {
        if self.active {
            end_trans(self.handle);
            self.active = false;
        }
    }
}

impl Drop for TransactionGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            end_trans(self.handle);
            self.active = false;
        }
    }
}

impl std::ops::Deref for TransactionGuard<'_> {
    type Target = alpm::Alpm;

    fn deref(&self) -> &Self::Target {
        self.handle
    }
}

impl std::ops::DerefMut for TransactionGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.handle
    }
}

pub fn start_trans(h: &mut alpm::Alpm, flags: alpm::TransFlag) -> anyhow::Result<TransactionGuard<'_>> {
    trans_init(h, flags)?;
    Ok(TransactionGuard { handle: h, active: true })
}

pub fn trans_init(h: &mut alpm::Alpm, flags: alpm::TransFlag) -> anyhow::Result<()> {
    INTERRUPTED.store(false, Ordering::SeqCst);
    h.trans_init(flags).map_err(|e| anyhow::anyhow!("init transaction: {e}"))?;
    // Claim the lock only after libalpm creates it.
    let lock = crate::constants::lock_file();
    let lock_str = lock.to_str().context("lock file path contains non-UTF8 characters")?;
    crate::set_lockfile(lock_str);
    Ok(())
}

/// Publish the handle only once commit starts. Prepare-phase errors must not
/// leave `ACTIVE` pointing at a handle that is about to be dropped.
pub fn begin_commit(h: &mut alpm::Alpm) {
    ACTIVE.store(h as *mut alpm::Alpm, Ordering::SeqCst);
}

pub fn was_interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

pub fn end_trans(h: &mut alpm::Alpm) {
    ACTIVE.store(std::ptr::null_mut(), Ordering::SeqCst);
    if let Err(e) = h.trans_release() {
        eprintln!("  {} trans_release failed: {}", crate::display::style::yellow("warning:"), e);
    }
    crate::clear_lockfile();
}
