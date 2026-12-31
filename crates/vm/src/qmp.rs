use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

pub struct QmpClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl QmpClient {
    pub fn connect(port: u16, timeout: Duration) -> io::Result<Self> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let _ = stream.set_nodelay(true);
        let writer = stream.try_clone()?;
        let mut client = Self {
            reader: BufReader::new(stream),
            writer,
        };
        let _greeting = client.read_json()?;
        client.execute("qmp_capabilities", None)?;
        Ok(client)
    }

    fn read_json(&mut self) -> io::Result<Value> {
        let mut line = String::new();
        let n = self.reader.read_line(&mut line)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "qmp eof"));
        }
        serde_json::from_str(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn execute(&mut self, cmd: &str, args: Option<Value>) -> io::Result<Value> {
        let req = match args {
            Some(a) => json!({ "execute": cmd, "arguments": a }),
            None => json!({ "execute": cmd }),
        };
        let mut bytes = serde_json::to_vec(&req)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        bytes.push(b'\n');
        self.writer.write_all(&bytes)?;
        self.writer.flush()?;
        loop {
            let v = self.read_json()?;
            if v.get("event").is_some() {
                continue;
            }
            if let Some(err) = v.get("error") {
                return Err(io::Error::other(format!("QMP error: {err}")));
            }
            return Ok(v.get("return").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn system_powerdown(&mut self) -> io::Result<()> {
        self.execute("system_powerdown", None)?;
        Ok(())
    }

    pub fn screendump(&mut self, ppm_path: &Path) -> io::Result<()> {
        self.execute(
            "screendump",
            Some(json!({ "filename": ppm_path.to_string_lossy() })),
        )?;
        Ok(())
    }

    pub fn query_status(&mut self) -> io::Result<String> {
        let v = self.execute("query-status", None)?;
        Ok(v.get("status")
            .and_then(|s| s.as_str())
            .unwrap_or("unknown")
            .to_string())
    }

    pub fn quit(&mut self) -> io::Result<()> {
        self.execute("quit", None)?;
        Ok(())
    }
}
