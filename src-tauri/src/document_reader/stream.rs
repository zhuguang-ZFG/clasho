//! One binary response owns one reserved block until WebView2 consumes or drops it.

use std::{ffi::c_void, ptr, sync::Mutex};

use windows::{
    core::{implement, Ref, Result, HRESULT},
    Win32::{
        Foundation::{
            E_NOTIMPL, E_POINTER, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION, STG_E_REVERTED,
            S_FALSE, S_OK,
        },
        System::Com::{
            ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC,
            STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
        },
    },
};

use crate::sync_utils::MutexExt;

use super::files::ReadBlock;

#[derive(Default)]
struct Cursor {
    block: Option<ReadBlock>,
    position: usize,
}

#[implement(IStream)]
struct ResponseStream {
    cursor: Mutex<Cursor>,
    length: usize,
}

pub(super) fn response_stream(block: ReadBlock) -> IStream {
    ResponseStream {
        length: block.len(),
        cursor: Mutex::new(Cursor {
            block: Some(block),
            position: 0,
        }),
    }
    .into()
}

impl ISequentialStream_Impl for ResponseStream_Impl {
    fn Read(&self, destination: *mut c_void, requested: u32, transferred: *mut u32) -> HRESULT {
        // COM owns the destination and any optional byte-count output for this call.
        if !transferred.is_null() {
            unsafe {
                transferred.write(0);
            }
        }
        if requested == 0 {
            return S_OK;
        }
        if destination.is_null() {
            return E_POINTER;
        }
        let mut cursor = self.cursor.lock_recover();
        let Some(block) = cursor.block.as_ref() else {
            return if cursor.position == self.length {
                S_FALSE
            } else {
                STG_E_REVERTED
            };
        };
        let start = cursor.position;
        let count = (self.length - start).min(requested as usize);
        if count == 0 {
            drop(cursor.block.take());
            return S_FALSE;
        }
        // The session guard linearizes each copy with native close/revoke.
        if block
            .while_open(|bytes| unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr().add(start), destination.cast(), count);
            })
            .is_err()
        {
            drop(cursor.block.take());
            return STG_E_REVERTED;
        }
        cursor.position += count;
        if cursor.position == self.length {
            drop(cursor.block.take());
        }
        if !transferred.is_null() {
            unsafe {
                transferred.write(count as u32);
            }
        }
        if count == requested as usize {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Write(&self, _: *const c_void, _: u32, written: *mut u32) -> HRESULT {
        if !written.is_null() {
            unsafe {
                written.write(0);
            }
        }
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for ResponseStream_Impl {
    fn Seek(&self, delta: i64, origin: STREAM_SEEK, output: *mut u64) -> Result<()> {
        let mut cursor = self.cursor.lock_recover();
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => cursor.position,
            STREAM_SEEK_END => self.length,
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let position = (base as u64)
            .checked_add_signed(delta)
            .filter(|position| *position <= self.length as u64)
            .ok_or(STG_E_INVALIDFUNCTION)?;
        if cursor.block.is_none() && position != cursor.position as u64 {
            return Err(STG_E_REVERTED.into());
        }
        cursor.position = position as usize;
        if !output.is_null() {
            unsafe {
                output.write(position);
            }
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn CopyTo(&self, _: Ref<'_, IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn Revert(&self) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, output: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if output.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            output.write(STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.length as u64,
                ..Default::default()
            });
        }
        Ok(())
    }
}
