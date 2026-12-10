//! Loopback port ownership for readiness checks.
//!
//! Readiness must prove that the listening socket belongs to the process this
//! launch created, not to some unrelated server that happened to answer. This
//! queries the IPv4 listener table and returns the owning PID for a port.

use std::{io, mem::size_of};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_LISTEN,
        TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::AF_INET,
};

pub(crate) fn owner_pid(port: u16) -> io::Result<Option<u32>> {
    let mut size = 0u32;
    let probe = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if probe != 0 && probe != ERROR_INSUFFICIENT_BUFFER {
        return Err(io::Error::from_raw_os_error(probe as i32));
    }
    if size < size_of::<MIB_TCPTABLE_OWNER_PID>() as u32 {
        size = size_of::<MIB_TCPTABLE_OWNER_PID>() as u32;
    }
    let mut buffer = vec![0u8; size as usize];
    let result = unsafe {
        GetExtendedTcpTable(
            buffer.as_mut_ptr().cast(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    // SAFETY: the API filled at least one table header into the buffer and
    // reported the number of rows that follow it.
    let table = unsafe { &*buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>() };
    let rows =
        unsafe { std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize) };
    let found = rows.iter().find(|row: &&MIB_TCPROW_OWNER_PID| {
        row.dwState == MIB_TCP_STATE_LISTEN as u32 && local_port(row) == port
    });
    Ok(found.map(|row| row.dwOwningPid))
}

fn local_port(row: &MIB_TCPROW_OWNER_PID) -> u16 {
    u16::from_be((row.dwLocalPort & 0xffff) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn reports_the_owning_pid_while_listening_and_nothing_after_close() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(owner_pid(port).unwrap(), Some(std::process::id()));
        drop(listener);
        assert_eq!(owner_pid(port).unwrap(), None);
    }

    #[test]
    fn unbound_port_has_no_owner() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(owner_pid(port).unwrap(), None);
    }
}
