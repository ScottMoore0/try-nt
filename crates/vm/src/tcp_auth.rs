use crate::runner::VmError;

#[cfg(windows)]
pub fn verify_peer_pid(local_port: u16, peer_port: u16, expected_pid: u32) -> Result<bool, VmError> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut size: u32 = 4096;
    let mut buf = vec![0u8; size as usize];
    for _ in 0..4 {
        let rc = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if rc == NO_ERROR {
            if buf.len() < 4 {
                return Ok(false);
            }
            let count = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_size = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
            let max_rows = (buf.len().saturating_sub(4)) / row_size;
            let rows = count.min(max_rows);
            let base = unsafe { buf.as_ptr().add(4) as *const MIB_TCPROW_OWNER_PID };
            for i in 0..rows {
                let row = unsafe { &*base.add(i) };
                let r_local_port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
                let r_remote_port = u16::from_be((row.dwRemotePort & 0xffff) as u16);
                if r_local_port == peer_port && r_remote_port == local_port {
                    return Ok(row.dwOwningPid == expected_pid);
                }
            }
            return Ok(false);
        }
        if rc != ERROR_INSUFFICIENT_BUFFER {
            return Err(VmError::Auth(format!("GetExtendedTcpTable failed: {rc}")));
        }
        buf.resize(size as usize + 1024, 0);
    }
    Err(VmError::Auth("GetExtendedTcpTable buffer retries exhausted".into()))
}

#[cfg(not(windows))]
pub fn verify_peer_pid(_local_port: u16, _peer_port: u16, _expected_pid: u32) -> Result<bool, VmError> {
    Ok(true)
}
