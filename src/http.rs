//! GET HTTP(S) avec les API du système, sans crate : NSURLSession (macOS), WinHTTP (Windows).
//! Appelé depuis un fil secondaire (jamais le fil de l'interface). Redirections suivies par le
//! système ; l'adresse finale est rendue pour être vérifiée par l'appelant. Session éphémère :
//! ni cookies ni cache partagés avec les pages.

use std::time::Duration;

/// Réponse 200 : corps et adresse finale (après redirections).
#[derive(Debug)]
pub struct Reply {
    pub body: Vec<u8>,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    /// Pas de réseau, délai dépassé, TLS refusé…
    Network,
    NotFound,
    Status(u16),
    TooLarge,
    /// Système sans client HTTP natif branché (Linux).
    #[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
    Unsupported,
}

pub fn get(url: &str, max: usize, timeout: Duration) -> Result<Reply, Error> {
    platform::get(url, max, timeout)
}

/// En-tête User-Agent des requêtes de Plume (GitHub refuse les requêtes sans).
fn user_agent() -> String {
    format!("Plume/{}", env!("CARGO_PKG_VERSION"))
}

fn status(code: u16) -> Result<(), Error> {
    match code {
        200 => Ok(()),
        404 => Err(Error::NotFound),
        c => Err(Error::Status(c)),
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::sync::mpsc;

    use block2::RcBlock;
    use objc2_foundation::{
        NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLResponse, NSURLSession,
        NSURLSessionConfiguration,
    };

    pub fn get(url: &str, max: usize, timeout: Duration) -> Result<Reply, Error> {
        let nsurl = NSURL::URLWithString(&NSString::from_str(url)).ok_or(Error::Network)?;
        let request = NSMutableURLRequest::requestWithURL(&nsurl);
        request.setTimeoutInterval(timeout.as_secs_f64());
        request.setValue_forHTTPHeaderField(Some(&NSString::from_str(&user_agent())), &NSString::from_str("User-Agent"));
        let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        let session = NSURLSession::sessionWithConfiguration(&config);

        let (tx, rx) = mpsc::channel::<Result<Reply, Error>>();
        let handler = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
            // SAFETY : objets valides le temps de l'appel (arguments du gestionnaire).
            let (data, response) = unsafe { (data.as_ref(), response.as_ref()) };
            let result = match (data, response, error.is_null()) {
                (Some(data), Some(response), true) => {
                    let code = response.downcast_ref::<NSHTTPURLResponse>().map_or(0, |r| r.statusCode());
                    let url = response.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
                    status(code as u16).and_then(|_| if data.length() > max { Err(Error::TooLarge) } else { Ok(Reply { body: data.to_vec(), url }) })
                }
                _ => Err(Error::Network),
            };
            let _ = tx.send(result);
        });
        // SAFETY : le gestionnaire ne garde que l'émetteur du canal (Send) ; appelé une fois.
        let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &handler) };
        task.resume();
        let result = rx.recv_timeout(timeout + Duration::from_secs(5)).unwrap_or(Err(Error::Network));
        task.cancel();
        session.finishTasksAndInvalidate();
        result
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::ffi::c_void;

    use windows::{
        Win32::Networking::WinHttp::*,
        core::{HSTRING, PCWSTR},
    };

    /// Poignée WinHTTP fermée à la fin de la portée.
    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    /// « https://hôte[:port]/chemin » → (https, hôte, port, chemin).
    fn split(url: &str) -> Option<(bool, String, u16, String)> {
        let (secure, rest) = match url.split_once("://")? {
            ("https", r) => (true, r),
            ("http", r) => (false, r),
            _ => return None,
        };
        let (authority, path) = rest.find('/').map_or((rest, "/"), |i| (&rest[..i], &rest[i..]));
        if authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().ok()?),
            None => (authority, if secure { 443 } else { 80 }),
        };
        Some((secure, host.to_owned(), port, path.to_owned()))
    }

    pub fn get(url: &str, max: usize, timeout: Duration) -> Result<Reply, Error> {
        let (secure, host, port, path) = split(url).ok_or(Error::Network)?;
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        unsafe {
            let session = Handle(WinHttpOpen(&HSTRING::from(user_agent()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
            if session.0.is_null() {
                return Err(Error::Network);
            }
            let _ = WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
            let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0));
            if connect.0.is_null() {
                return Err(Error::Network);
            }
            let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let request = Handle(WinHttpOpenRequest(connect.0, &HSTRING::from("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags));
            if request.0.is_null() {
                return Err(Error::Network);
            }
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| Error::Network)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| Error::Network)?;

            let mut code = 0u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as *mut c_void), &mut size, std::ptr::null_mut())
                .map_err(|_| Error::Network)?;
            status(code as u16)?;

            // Adresse finale, après redirections.
            let mut buf = vec![0u16; 4096];
            let mut len = (buf.len() * 2) as u32;
            WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, Some(buf.as_mut_ptr() as *mut c_void), &mut len).map_err(|_| Error::Network)?;
            let final_url = String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').to_owned();

            let mut body = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read).map_err(|_| Error::Network)?;
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
                if body.len() > max {
                    return Err(Error::TooLarge);
                }
            }
            Ok(Reply { body, url: final_url })
        }
    }

    #[cfg(test)]
    #[test]
    fn urls() {
        assert_eq!(split("https://github.com/a/b?c"), Some((true, "github.com".into(), 443, "/a/b?c".into())));
        assert_eq!(split("http://127.0.0.1:8765/x"), Some((false, "127.0.0.1".into(), 8765, "/x".into())));
        assert_eq!(split("https://u@evil.com/"), None);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub fn get(_: &str, _: usize, _: Duration) -> Result<Reply, Error> {
        let _ = (user_agent(), status(200));
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Réseau réel (cargo test -- --ignored) : page publique de GitHub, 404, limite de taille.
    #[test]
    #[ignore]
    fn github() {
        let r = get("https://github.com/", 10 * 1024 * 1024, Duration::from_secs(20)).unwrap();
        assert!(r.url.starts_with("https://github.com/") && !r.body.is_empty(), "{}", r.url);
        assert_eq!(get("https://github.com/plume-page-absente-404", 1024 * 1024, Duration::from_secs(20)).err(), Some(Error::NotFound));
        assert_eq!(get("https://github.com/", 10, Duration::from_secs(20)).err(), Some(Error::TooLarge));
    }
}
