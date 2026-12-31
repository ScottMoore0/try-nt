use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};

use crate::messages::{MAX_FRAME_BYTES, Message};

pub trait Transport: Send {
    fn send(&mut self, msg: &Message) -> io::Result<()>;
    fn recv(&mut self) -> io::Result<Message>;
    fn shutdown(&mut self) -> io::Result<()>;
}

pub struct TcpTransport {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl TcpTransport {
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        let _ = stream.set_nodelay(true);
        let writer = stream.try_clone()?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
        })
    }

    pub fn try_clone_writer(&self) -> io::Result<TcpStream> {
        self.writer.try_clone()
    }
}

pub fn write_message<W: Write>(w: &mut W, msg: &Message) -> io::Result<()> {
    let mut line = serde_json::to_vec(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if line.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame exceeds MAX_FRAME_BYTES"));
    }
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

pub fn read_message<R: BufRead>(r: &mut R) -> io::Result<Message> {
    let mut buf = Vec::with_capacity(256);
    let mut total = 0usize;
    loop {
        let avail = r.fill_buf()?;
        if avail.is_empty() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            total += take;
            if total > MAX_FRAME_BYTES + 1 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
            }
            buf.extend_from_slice(&avail[..pos]);
            r.consume(take);
            break;
        }
        let n = avail.len();
        total += n;
        if total > MAX_FRAME_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
        }
        buf.extend_from_slice(avail);
        r.consume(n);
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

impl Transport for TcpTransport {
    fn send(&mut self, msg: &Message) -> io::Result<()> {
        write_message(&mut self.writer, msg)
    }

    fn recv(&mut self) -> io::Result<Message> {
        read_message(&mut self.reader)
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.writer.shutdown(Shutdown::Both)
    }
}
