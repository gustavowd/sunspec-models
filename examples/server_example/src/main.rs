use std::{
    fs::File,
    io::{self, BufReader},
    net::SocketAddr,
    path::Path,
    sync::Arc
};
 
use futures::future;
use futures_time::prelude::*;
use pkcs8::der::Decode;
use rustls_pemfile::{certs, pkcs8_private_keys, ec_private_keys};
use rustls::server::WebPkiClientVerifier;
use sunspec_models::models::{Error as ModelError, Model, Model1, Model701, Model702, Model704, Model705, Models};
use tokio::net::TcpListener;
use tokio_modbus::{
    prelude::*,
    server::tcp::Server
};
use tokio_rustls::rustls;
use pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::TlsAcceptor;
use tokio::sync::Mutex;
use ini::Ini;

mod model_init;
use model_init::*;

use rustls::crypto::{CryptoProvider, aws_lc_rs as provider};

fn load_certs(path: &Path) -> io::Result<Vec<CertificateDer<'static>>> {
    certs(&mut BufReader::new(File::open(path)?)).collect()
}

fn load_keys(path: &Path, password: Option<&str>) -> io::Result<PrivateKeyDer<'static>> {
    if let Some(password) = password {
        let content = std::fs::read(path)?;
        decrypt_key(&content, password)
    } else {
        let content = std::fs::read(path)?;
        if content.starts_with("-----BEGIN EC PRIVATE KEY".as_bytes()) {
            ec_private_keys(&mut BufReader::new(File::open(path)?))
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing EC private key"))?
            .map(Into::into)
        }else{
            pkcs8_private_keys(&mut BufReader::new(File::open(path)?))
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing PKCS#8 private key"))?
            .map(Into::into)
        }
    }
}

fn decrypt_key(content: &[u8], password: &str) -> io::Result<PrivateKeyDer<'static>> {
    let key = pem::parse_many(content)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?
        .into_iter()
        .find(|key| key.tag() == "ENCRYPTED PRIVATE KEY")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing encrypted private key"))?;
    let encrypted = pkcs8::EncryptedPrivateKeyInfoRef::from_der(key.contents())
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let decrypted = encrypted
        .decrypt(password)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    Ok(PrivatePkcs8KeyDer::from(decrypted.as_bytes().to_vec()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pkcs8::{pkcs5::pbes2::Parameters, PrivateKeyInfoRef};
    use std::{
        io::Write,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn encrypted_pkcs8_loads_and_rejects_wrong_password() {
        let mut der = vec![
            0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ];
        der.extend([0u8; 32]);
        let key = PrivateKeyInfoRef::try_from(der.as_slice()).unwrap();
        let params =
            Parameters::generate_pbkdf2_sha256_aes256cbc(1000, &[1; 16], [2; 16]).unwrap();
        let encrypted = key.encrypt_with_params(params, "correct").unwrap();
        let pem = pem::encode(&pem::Pem::new("ENCRYPTED PRIVATE KEY", encrypted.as_bytes()));

        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir()
            .join(format!("sunspec-key-{}-{unique}.pem", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(pem.as_bytes()).unwrap();
        drop(file);
        let loaded = load_keys(&path, Some("correct"));
        let wrong_password = load_keys(&path, Some("wrong"));
        let plain_pem = pem::encode(&pem::Pem::new("PRIVATE KEY", der.clone()));
        std::fs::write(&path, plain_pem).unwrap();
        let plain = load_keys(&path, None);
        std::fs::remove_file(&path).unwrap();

        let loaded = loaded.unwrap();
        assert!(matches!(loaded, PrivateKeyDer::Pkcs8(_)));
        assert_eq!(loaded.secret_der(), der);
        assert!(wrong_password.is_err());
        assert_eq!(plain.unwrap().secret_der(), der);
        assert!(decrypt_key(b"not PEM", "correct").is_err());
    }
}


struct Service {
    data: Arc<Mutex<Models>>,
}

impl Service {
    fn new(init_data: Arc<Mutex<Models>>) -> Self {
        Self {
            data: init_data,
        }
    }
}

impl tokio_modbus::server::Service for Service {
    type Request = SlaveRequest<'static>;
    type Response = Response;
    type Exception = ExceptionCode;
    type Future = future::Ready<Result<Self::Response, Self::Exception>>;

    fn call(&self, req: Self::Request) -> Self::Future
    {
        let res = match req.request.clone() {
            Request::ReadHoldingRegisters(addr, cnt) => {
                futures::executor::block_on(async {
                    let models = self.data.lock()
                        .timeout(futures_time::time::Duration::from_millis(50))
                        .await
                        .map_err(|_| ExceptionCode::ServerDeviceBusy)?;
                    models.read_registers(addr, cnt)
                        .map(Response::ReadHoldingRegisters)
                        .map_err(model_error)
                })
            },
            Request::WriteMultipleRegisters(addr, regs) => {
                futures::executor::block_on(async {
                    let mut models = self.data.lock()
                        .timeout(futures_time::time::Duration::from_millis(50))
                        .await
                        .map_err(|_| ExceptionCode::ServerDeviceBusy)?;
                    models.write_registers(addr, &regs).map_err(model_error)?;
                    Ok(Response::WriteMultipleRegisters(addr, regs.len() as u16))
                })
            },
            _ => Err(ExceptionCode::IllegalFunction)
        };
        future::ready(res)
    }
}

fn model_error(error: ModelError) -> ExceptionCode {
    match error {
        ModelError::InvalidAddress | ModelError::ReadOnlyPoint(_) => ExceptionCode::IllegalDataAddress,
        ModelError::PartialPoint | ModelError::InvalidString(_) => ExceptionCode::IllegalDataValue,
        ModelError::LengthOverflow | ModelError::InvalidLayout(_) => ExceptionCode::ServerDeviceFailure,
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let socket_addr_result = "0.0.0.0:8802".parse();
    let socket_addr = match socket_addr_result {
        Ok(addr) => addr,
        Err(error) => panic!("Fail to parse socket address: {:?}", error),
    };

    let data: Arc<Mutex<Models>> = Arc::new(Mutex::new(Models::new()));
    let mut new_model = data.lock().await;
    new_model.models.push(Model1::default().into());
    new_model.models.push(Model701::default().into());
    new_model.models.push(Model702::default().into());
    new_model.models.push(Model704::default().into());
    new_model.models.push(Model705::default().into());

    let conf_file = Ini::load_from_file("conf/inverter.ini");

    let mut manufactor: String = String::new();
    let mut inverter_model: String = String::new();
    let mut wmaxrtg: u16 = 0;
    let mut woverextrtg: u16 = 0;
    let mut woverextrtgpf: u16 = 0;
    let mut wundextrtg: u16 = 0;
    let mut wundextrtgpf: u16 = 0;
    let mut vamaxrtg: u16 = 0;
    let mut varmaxinjrtg: u16 = 0;
    let mut varmaxabsrtg: u16 = 0;
    let mut vnomrtg: u16 = 0;
    match conf_file {
        Ok(conf) => {
            for (sec, prop) in conf.iter() {
                if let Some(sec) = sec {
                    if sec.contains("Model1"){
                        for (k, v) in prop.iter() {
                            if k.contains("MANUFACTOR"){
                                manufactor = v.to_string();
                            }else if k.contains("INVERTER_MODEL"){
                                inverter_model = v.to_string();
                            }
                        }
                    }else if sec.contains("Model702"){
                        for (k, v) in prop.iter() {
                            if k.contains("W_MAX_RTG"){
                                println!("Getting W Max Rating");
                                if let Ok(tmp) = v.parse::<u16>() {
                                    println!("W Max Rating: {} W", tmp);
                                    wmaxrtg = tmp;
                                }
                            }else if k.contains("W_OVER_EXT_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    woverextrtg = tmp;
                                }
                            }else if k.contains("W_OVER_EXT_RTG_PF"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    woverextrtgpf = tmp;
                                }
                            }else if k.contains("W_UND_EXT_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    wundextrtg = tmp;
                                }
                            }else if k.contains("W_UND_EXT_RTG_PF"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    wundextrtgpf = tmp;
                                }
                            }else if k.contains("VA_MAX_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    vamaxrtg = tmp;
                                }
                            }else if k.contains("VAR_MAX_INJ_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    varmaxinjrtg = tmp;
                                }
                            }else if k.contains("VAR_MAX_ABS_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    varmaxabsrtg = tmp;
                                }
                            }else if k.contains("V_NOM_RTG"){
                                if let Ok(tmp) = v.parse::<u16>() {
                                    vnomrtg = tmp;
                                }
                            }
                        }
                    }
                }
            }
        }
        Err(e) => {
            println!("Error in file daemon.ini: {}", e);
            return Err(Box::from(e));
        }
    }

    
    for model in &mut new_model.models {
        match model {
            Model::Model1(model) => {
                model.mn = manufactor.clone();
                model.md = inverter_model.clone();
            }
            Model::Model701(model) => {
                model_701_create_data(model);
                model.w = 10234;
                model.totwhinj = 235678;
            }
            Model::Model702(model) => {
                model_702_create_data(model);
                model.wmaxrtg = wmaxrtg;
                model.wovrextrtg = woverextrtg;
                model.wovrextrtgpf = woverextrtgpf;
                model.wundextrtg = wundextrtg;
                model.wundextrtgpf = wundextrtgpf;
                model.vamaxrtg = vamaxrtg;
                model.varmaxinjrtg = varmaxinjrtg;
                model.varmaxabsrtg = varmaxabsrtg;
                model.vnomrtg = vnomrtg;
            }
            Model::Model704(model) => model_704_create_data(model),
            Model::Model705(model) => model_705_create_data(model),
            _ => {}
        }
    }
    new_model.to_registers()?;
    drop(new_model);

    tokio::select! {
        _ = server_context(socket_addr, Arc::clone(&data)) => unreachable!(),
    }
}

async fn server_context(socket_addr: SocketAddr, data: Arc<Mutex<Models>>) -> anyhow::Result<()> {
    let listener = TcpListener::bind(socket_addr).await?;
    let server = Server::new(listener);

    let data_pointer = &data;
    let on_connected = |stream, _socket_addr| async move {
        let cert_path = Path::new("./pki/serverv3.pem");
        let key_path = Path::new("./pki/serverv3.key");
        let certs = load_certs(cert_path)?;

        let mut root_cert_store = tokio_rustls::rustls::RootCertStore::empty();
        let ca_path = Path::new("./pki/cav3.pem");
        let mut pem = BufReader::new(File::open(ca_path)?);
        let ca_certs = rustls_pemfile::certs(&mut pem).collect::<Result<Vec<_>, _>>()?;
        root_cert_store.add_parsable_certificates(ca_certs);

        let client_auth = WebPkiClientVerifier::builder(root_cert_store.into())
            .build()
            .unwrap();

        let key = load_keys(key_path, None)?;

        /*
        let config = rustls::ServerConfig::builder()
            .with_client_cert_verifier(client_auth)
            .with_single_cert(certs, key)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        */

        let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(
            CryptoProvider {
                cipher_suites:
                vec![provider::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256],      // chipher suite
                kx_groups: vec![provider::kx_group::SECP256R1],                             // key exchange algorithm
                ..provider::default_provider()
            }
            .into()
        )
        .with_protocol_versions(&[&rustls::version::TLS12])
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?
        .with_client_cert_verifier(client_auth)
        .with_single_cert(certs, key)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;

        let acceptor = TlsAcceptor::from(Arc::new(config));

        let service = Service::new(Arc::clone(data_pointer));
        let stream = acceptor.accept(stream).await;
        match stream {
            Ok(stream) => {
                println!("Connected: {:?}", stream);
                Ok(Some((service, stream)))
            },
            Err(_) => Ok(None),
        }
        
    };
    let on_process_error = |err| {
        eprintln!("{err}");
    };
    server.serve(&on_connected, on_process_error).await?;
    Ok(())
}
