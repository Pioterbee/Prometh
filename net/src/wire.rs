//! Protokół na strumieniu między dwoma telefonami.
//!
//! Strona łącząca się wysyła nagłówek [`MAGIC`], a potem dowolną liczbę ramek:
//! `długość u32 BE | bajty ramki`. Odbiorca po przetworzeniu **każdej** ramki
//! odpowiada jednym bajtem: [`ACK_OK`] (zapisana — nie wysyłaj ponownie) albo
//! [`ACK_RETRY`] (chwilowy problem po stronie odbiorcy — spróbuj później).
//! Nadawca usuwa ramkę z kolejki dopiero po `ACK_OK`, więc zerwane połączenie
//! nie gubi wiadomości.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Nagłówek połączenia: nazwa i wersja protokołu przewodowego.
pub const MAGIC: &[u8; 8] = b"PROMETH1";
/// Ramka zapisana przez odbiorcę.
pub const ACK_OK: u8 = 0x01;
/// Odbiorca nie mógł teraz przetworzyć ramki.
pub const ACK_RETRY: u8 = 0x00;
/// Największa dopuszczalna ramka (zgodnie z rdzeniem).
pub const MAX_FRAME: usize = 16384;

pub async fn write_magic<S: AsyncWrite + Unpin>(s: &mut S) -> io::Result<()> {
    s.write_all(MAGIC).await?;
    s.flush().await
}

pub async fn read_magic<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<()> {
    let mut buf = [0u8; 8];
    s.read_exact(&mut buf).await?;
    if &buf != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "zły nagłówek"));
    }
    Ok(())
}

pub async fn write_frame<S: AsyncWrite + Unpin>(s: &mut S, frame: &[u8]) -> io::Result<()> {
    if frame.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "ramka za duża"));
    }
    s.write_all(&(frame.len() as u32).to_be_bytes()).await?;
    s.write_all(frame).await?;
    s.flush().await
}

/// Czyta ramkę; `Ok(None)` oznacza poprawne zamknięcie strumienia przez nadawcę.
pub async fn read_frame<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match s.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "zła długość ramki",
        ));
    }
    let mut buf = vec![0u8; len];
    s.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

pub async fn write_ack<S: AsyncWrite + Unpin>(s: &mut S, ok: bool) -> io::Result<()> {
    s.write_all(&[if ok { ACK_OK } else { ACK_RETRY }]).await?;
    s.flush().await
}

pub async fn read_ack<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<bool> {
    let mut b = [0u8; 1];
    s.read_exact(&mut b).await?;
    Ok(b[0] == ACK_OK)
}
