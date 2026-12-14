//! Per-user native protection. Keep process policy and host bindings in the app.
use base64::{engine::general_purpose::STANDARD, Engine};
#[cfg(not(windows))]
use std::{io::Write, process::{Command, Stdio}};

#[cfg(not(windows))]
fn run(mut command: Command, input: Option<&str>) -> Result<String, String> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("Credential store unavailable: {error}"))?;
    let written = if let Some(data) = input {
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(data.as_bytes())
    } else {
        Ok(())
    };
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err("The system credential store could not complete the request.".into());
    }
    written.map_err(|error| error.to_string())?;
    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|_| "Invalid credential-store response.".into())
}

#[cfg(not(windows))]
const SERVICE: &str = "org.server_launcher.ssh";

#[cfg(not(windows))]
pub fn protect(password: &str, binding: &str) -> Result<String, String> {
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| "Could not generate a credential identifier.")?;
    let key = STANDARD.encode(nonce);
    let mut command = Command::new("secret-tool");
    command.args([
        "store",
        "--label=Server Launcher SSH",
        "application",
        SERVICE,
        "credential",
        &key,
        "target",
        binding,
    ]);
    run(command, Some(&STANDARD.encode(password)))?;
    Ok(key)
}

#[cfg(not(windows))]
pub fn load(reference: &str, binding: &str) -> Result<String, String> {
    let mut command = Command::new("secret-tool");
    command.args([
        "lookup",
        "application",
        SERVICE,
        "credential",
        reference,
        "target",
        binding,
    ]);
    decode(&run(command, None)?)
}

#[cfg(windows)]
fn dpapi(input: &[u8], binding: &str, protect: bool) -> Result<String, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    use zeroize::Zeroize;

    fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(|_| "Credential is too large.")?,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }
    let input = blob(input)?;
    // Preserve .NET ProtectedData's CurrentUser scope and exact UTF-8 entropy.
    let entropy = blob(binding.as_bytes())?;
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads both borrowed input buffers during this call only.
    // The successful output belongs to us until LocalFree, including on bad UTF-8.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), flags, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), flags, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("Could not access this Windows credential.".into());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = if protect {
            Ok(STANDARD.encode(&*bytes))
        } else {
            std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| "Invalid protected credential.".into())
        };
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        result
    }
}

#[cfg(windows)]
pub fn protect(password: &str, binding: &str) -> Result<String, String> {
    dpapi(password.as_bytes(), binding, true)
}

#[cfg(windows)]
pub fn load(reference: &str, binding: &str) -> Result<String, String> {
    let blob = STANDARD.decode(reference).map_err(|_| "Invalid protected credential.")?;
    dpapi(&blob, binding, false)
}

#[cfg(not(windows))]
fn decode(value: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| "Invalid protected credential.")?;
    String::from_utf8(bytes).map_err(|_| "Invalid protected credential.".into())
}

pub fn discard(references: Vec<String>) {
    #[cfg(not(windows))]
    if !references.is_empty() {
        std::thread::spawn(move || {
            for reference in references {
                let mut command = Command::new("secret-tool");
                command.args(["clear", "application", SERVICE, "credential", &reference]);
                if let Err(error) = run(command, None) {
                    eprintln!("Could not remove an unused SSH credential: {error}");
                }
            }
        });
    }
    #[cfg(windows)]
    drop(references); // DPAPI stores the protected bytes in the config itself.
}
