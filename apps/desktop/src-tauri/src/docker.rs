//! O socket Docker deste Mac, ligado ao `serve docker-api` do convidado.
//!
//! Metade do valor do Docker Desktop é as ferramentas que as pessoas JÁ têm
//! continuarem a funcionar: o `docker`, o `docker compose`, os Testcontainers,
//! o plugin do IDE. Todas falam a Docker Engine API por um socket unix, e o
//! motor já serve uma fatia dela (`delonix serve docker-api` — **21 rotas**
//! servidas e **7 recusadas pelo nome**, `--matrix` imprime a tabela). O que
//! faltava era essa fatia chegar ao Mac.
//!
//! **O transporte foi escolhido por medição, e a medição melhorou a
//! segurança.** O `serve docker-api` só aceita `unix://` — um `--addr
//! tcp://0.0.0.0:12375` tenta criar um SOCKET com esse nome e morre em
//! `bind: No such file or directory` (medido, 2026-12-04). Isso fecha a porta
//! ao desenho óbvio e mau: expor a API Docker em TCP na rede do convidado
//! deixaria QUALQUER processo deste Mac a controlar o motor. Fica unix→unix,
//! e o socket deste lado nasce `0600`.
//!
//! A ponte usa só contratos PÚBLICOS: `delonix machine ssh` para entrar no
//! convidado e `socat` para falar com o socket de lá. Nenhuma chave, nenhum
//! `ssh -L`, nenhum caminho privado do cliente. Medido: uma ida e volta por
//! `machine ssh` custa **0,01 s** neste Mac (o cliente multiplexa), por isso um
//! processo por ligação é um custo que se paga.
//!
//! **O socket do convidado fica no HOME dele, não em `/run`.** O default do
//! motor é `/run/delonix-docker.sock`, que precisa de root; o convidado corre
//! o motor como `delonix`. Medido: `/run/delonix-docker.sock` não existe.
//!
//! **Desligar fecha o socket DESTE lado e deixa o servidor de pé no
//! convidado.** Lá dentro ele é `0600` e só alcançável de dentro, por isso a
//! exposição a partir do Mac volta a zero; o que se ganha é o religar ser
//! imediato. A UI diz isto em vez de o deixar à imaginação.
//!
//! **E isto é opt-in.** Um socket Docker é uma superfície de controlo total do
//! motor — quem o lê cria, corre e remove workloads. Está `0600`, como o do
//! Docker Desktop, mas ligá-lo sem ninguém pedir não é uma decisão da app.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use tokio::task::JoinHandle;

/// Onde o convidado serve, expandido pela shell DELE (o `$HOME` do convidado
/// não é o deste Mac, e o utilizador do convidado é escolhido no `machine
/// init --guest-user`).
pub const GUEST_SOCK: &str = "$HOME/.delonix/docker.sock";

/// O comando que levanta o servidor no convidado, se ainda não estiver de pé.
///
/// Idempotente por construção: só arranca quando o socket não existe. O
/// `setsid` + `nohup` soltam-no da sessão ssh, que fecha a seguir — sem isso o
/// servidor morreria com ela.
pub fn ensure_server_cmd() -> String {
    format!(
        "mkdir -p \"$HOME/.delonix\"; \
         if [ ! -S {GUEST_SOCK} ]; then \
           (setsid nohup delonix serve docker-api --addr unix://{GUEST_SOCK} \
              >\"$HOME/.delonix/docker-api.log\" 2>&1 &); \
           sleep 2; \
         fi; \
         if [ -S {GUEST_SOCK} ]; then echo SERVINDO; \
         else echo FALHOU; tail -3 \"$HOME/.delonix/docker-api.log\" 2>/dev/null; fi"
    )
}

/// O comando que liga UMA ligação ao socket do convidado.
///
/// `socat` e não `nc`: o `nc -U` do convidado fecha o lado de saída quando a
/// entrada acaba, o que corta uma resposta em streaming (os logs e o `exec` da
/// fatia servida são exactamente isso).
pub fn relay_cmd() -> String {
    format!("exec socat - UNIX-CONNECT:{GUEST_SOCK}")
}

/// O comando que confirma que o convidado tem com que falar com um socket.
///
/// Sem `socat` TODAS as ligações falhariam calado — o erro tem de aparecer uma
/// vez, ao ligar, e não ligação a ligação.
pub fn probe_socat_cmd() -> &'static str {
    "command -v socat >/dev/null && echo TEM || echo FALTA"
}

/// Lê a resposta do `ensure_server_cmd`.
pub fn server_is_up(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "SERVINDO")
}

/// Lê a resposta do `probe_socat_cmd`.
pub fn guest_has_socat(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "TEM")
}

/// Onde o socket nasce deste lado. Nunca `~/.docker/`: essa pasta é do Docker
/// Desktop e de quem o instalou, e escrever lá seria pisar o que não é nosso.
pub fn mac_socket_path(home: &Path) -> PathBuf {
    home.join(".delonix").join("docker.sock")
}

/// O que a pessoa cola no ambiente para as ferramentas dela falarem connosco.
pub fn docker_host(sock: &Path) -> String {
    format!("unix://{}", sock.display())
}

struct Live {
    path: PathBuf,
    task: JoinHandle<()>,
}

#[derive(Default)]
pub struct Bridge {
    inner: Mutex<Option<Live>>,
}

#[derive(Debug, Default, Serialize)]
pub struct State {
    /// Ligado e a atender.
    pub on: bool,
    /// O `DOCKER_HOST` a colar, quando está ligado.
    pub docker_host: Option<String>,
    /// Porque é que não está ligado, quando o pedido falhou.
    pub problem: Option<String>,
}

impl Bridge {
    pub fn state(&self) -> State {
        match &*self.inner.lock().unwrap() {
            Some(l) => State { on: true, docker_host: Some(docker_host(&l.path)), problem: None },
            None => State::default(),
        }
    }

    pub fn off(&self) {
        if let Some(l) = self.inner.lock().unwrap().take() {
            l.task.abort();
            let _ = std::fs::remove_file(&l.path);
        }
    }

    /// Liga. O chamador já confirmou o convidado e o `socat` — aqui só nasce o
    /// socket e o laço que o atende.
    pub async fn on(&self, path: PathBuf, bin: PathBuf) -> Result<State, String> {
        if self.inner.lock().unwrap().is_some() {
            return Ok(self.state());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("não consegui criar {}: {e}", dir.display()))?;
        }
        // Um socket que ficou de uma sessão anterior não atende ninguém; o bind
        // falharia com "Address already in use" sobre um ficheiro morto.
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path)
            .map_err(|e| format!("não consegui abrir {}: {e}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| format!("não consegui pôr {} a 0600: {e}", path.display()))?;
        }

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut client, _)) = listener.accept().await else { continue };
                let bin = bin.clone();
                tokio::spawn(async move {
                    let mut child = match tokio::process::Command::new(&bin)
                        .args(["machine", "ssh", "--", "sh", "-lc", &relay_cmd()])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                    {
                        Ok(c) => c,
                        Err(_) => return,
                    };
                    let (Some(mut wi), Some(mut ro)) = (child.stdin.take(), child.stdout.take()) else { return };
                    let (mut cr, mut cw) = client.split();
                    let up = tokio::io::copy(&mut cr, &mut wi);
                    let down = tokio::io::copy(&mut ro, &mut cw);
                    let _ = tokio::join!(up, down);
                    let _ = child.kill().await;
                });
            }
        });
        *self.inner.lock().unwrap() = Some(Live { path: path.clone(), task });
        Ok(State { on: true, docker_host: Some(docker_host(&path)), problem: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_socket_nasce_no_nosso_sitio_e_nunca_no_do_docker_desktop() {
        let p = mac_socket_path(Path::new("/Users/alguem"));
        assert_eq!(p, PathBuf::from("/Users/alguem/.delonix/docker.sock"));
        // `~/.docker/run/docker.sock` é do Docker Desktop. Escrever lá seria
        // pisar uma instalação que não é nossa.
        assert!(!p.to_string_lossy().contains("/.docker/"));
    }

    #[test]
    fn o_docker_host_e_o_que_se_cola() {
        assert_eq!(
            docker_host(Path::new("/Users/alguem/.delonix/docker.sock")),
            "unix:///Users/alguem/.delonix/docker.sock"
        );
    }

    #[test]
    fn o_arranque_do_servidor_e_idempotente_e_nao_pede_root() {
        let c = ensure_server_cmd();
        // Só arranca se não houver socket — chamar duas vezes não levanta dois.
        assert!(c.contains("if [ ! -S"), "{c}");
        // E nunca no /run, que no convidado é de root (medido: não existe lá).
        assert!(!c.contains("/run/delonix-docker.sock"), "{c}");
        assert!(c.contains("$HOME/.delonix/docker.sock"), "{c}");
        // Solto da sessão ssh, que fecha a seguir.
        assert!(c.contains("setsid") && c.contains("nohup"), "{c}");
    }

    #[test]
    fn a_resposta_do_arranque_e_lida_pelo_que_diz() {
        assert!(server_is_up("SERVINDO"));
        assert!(server_is_up("algum ruido\nSERVINDO\n"));
        assert!(!server_is_up("FALHOU\nerror: bind failed"));
        // Vazio é falha, nunca sucesso: é o que um comando que nem correu dá.
        assert!(!server_is_up(""));
    }

    #[test]
    fn a_falta_de_socat_e_vista_uma_vez_e_nao_ligacao_a_ligacao() {
        assert!(guest_has_socat("TEM"));
        assert!(!guest_has_socat("FALTA"));
        assert!(!guest_has_socat(""));
    }

    #[test]
    fn a_ponte_usa_socat_e_nao_nc() {
        let c = relay_cmd();
        assert!(c.contains("socat"), "{c}");
        // O `nc -U` fecha a saída quando a entrada acaba e corta uma resposta
        // em streaming — e os logs e o exec da fatia servida são isso mesmo.
        assert!(!c.contains(" nc "), "{c}");
        // `exec` para que o socat SUBSTITUA a shell: sem isso fica uma shell
        // pendurada por cada ligação.
        assert!(c.starts_with("exec "), "{c}");
    }

    #[test]
    fn desligado_nao_promete_docker_host() {
        let b = Bridge::default();
        let s = b.state();
        assert!(!s.on);
        assert!(s.docker_host.is_none());
    }
}
