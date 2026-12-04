//! O convidado Linux onde o motor corre, visto pela app.
//!
//! No macOS o motor não está neste computador: corre numa VM que o
//! `delonix machine` cria e governa. Quando ela está em baixo a app dizia
//! «Engine inacessível» e acabava aí — sem dizer que há um convidado, sem
//! dizer que está parado, e sem um botão para o levantar. É o ecrã que o
//! Docker Desktop e o Podman Desktop põem em primeiro lugar.
//!
//! **O parser do `machine status` vive AQUI e só aqui.** O `forward.rs` já
//! precisava do endereço e tinha a sua própria leitura do mesmo texto; dois
//! leitores do mesmo formato são dois sítios para divergirem no dia em que o
//! motor mudar uma linha. Passou a chamar esta.
//!
//! A forma foi MEDIDA (cliente 0.2.1, 2026-12-04) e confirmada na fonte do
//! motor (`bins/delonix-machine/src/main.rs::cmd_status`): rótulo, dois
//! pontos, o valor alinhado numa coluna. `State` é exactamente `Running` ou
//! `Stopped`, decidido pela presença do supervisor; `Supervisor` só aparece a
//! correr; e `Address` vem `-` quando não há.
//!
//! Um convidado que não existe não é um erro a mostrar em vermelho — é o
//! estado normal de quem ainda não criou nenhum, e a resposta certa é dizer
//! como se cria.

use serde::Serialize;

/// O convidado, como o `machine status` o descreve.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Guest {
    pub name: String,
    /// A correr. O motor só escreve `Running` ou `Stopped`.
    pub running: bool,
    pub cpus: String,
    pub memory: String,
    pub disk: String,
    pub image: String,
    /// `None` quando o motor escreveu `-` (não há endereço).
    pub address: Option<String>,
    /// `false` enquanto o primeiro arranque não correu.
    pub provisioned: bool,
    pub engine: String,
    pub console: String,
}

/// O que a UI mostra.
#[derive(Debug, Clone, Default, Serialize)]
pub struct State {
    /// `None` quando não há convidado nenhum nesta máquina.
    pub guest: Option<Guest>,
    /// A razão, quando nem sequer se conseguiu perguntar (sem `machine` no
    /// CLI, que é o caso fora do macOS).
    pub problem: Option<String>,
}

/// Lê o `machine status`. `None` quando não há convidado.
///
/// Fail-closed de propósito: um texto que não traga `Name` nem `State` não é
/// um convidado meio-lido, é outra coisa — e inventar um a partir de metade
/// seria pior que não mostrar nenhum.
pub fn parse_status(text: &str) -> Option<Guest> {
    let mut g = Guest::default();
    let mut viu_nome = false;
    let mut viu_estado = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Name" => {
                g.name = v.to_string();
                viu_nome = true;
            }
            "State" => {
                g.running = v.eq_ignore_ascii_case("running");
                viu_estado = true;
            }
            "CPUs" => g.cpus = v.to_string(),
            "Memory" => g.memory = v.to_string(),
            // `60.0 GiB  (/caminho/disk.raw)` — a UI quer o tamanho, não o
            // caminho; quem quiser o caminho tem o `machine status`.
            "Disk" => g.disk = v.split("  (").next().unwrap_or(v).trim().to_string(),
            "Image" => g.image = v.to_string(),
            "Address" => g.address = (v != "-" && !v.is_empty()).then(|| v.to_string()),
            "Provisioned" => g.provisioned = v.starts_with("yes"),
            "Engine" => g.engine = v.to_string(),
            "Console" => g.console = v.to_string(),
            _ => {}
        }
    }
    (viu_nome && viu_estado).then_some(g)
}

/// O endereço de um convidado A CORRER, que é o único que serve para lhe
/// ligar. Um convidado parado tem um endereço que não atende — e um alvo que
/// não atende é pior que nenhum.
pub fn running_address(text: &str) -> Option<std::net::IpAddr> {
    let g = parse_status(text)?;
    if !g.running {
        return None;
    }
    g.address?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // O texto REAL deste Mac (cliente 0.2.1), copiado verbatim.
    const A_CORRER: &str = "Name:        default
State:       Running
Supervisor:  pid 56966
CPUs:        5
Memory:      4.0 GiB
Disk:        60.0 GiB  (/Users/leonelacbuela/.local/share/delonix/machines/default/disk.raw)
Image:       debian-13-genericcloud-arm64-20261123-2671.raw
MAC:         3e:c5:1d:a8:37:7a
Address:     192.168.64.6
Provisioned: yes
Engine:      delonix 0.2.1
Engine path: /home/delonix/.local/bin/delonix
Console:     /Users/leonelacbuela/.local/share/delonix/machines/default/console.log";

    // Parado: sem `Supervisor` e com `Address: -`. É o que o
    // `cmd_status` do motor escreve — a linha do supervisor é condicional e o
    // endereço cai para `-`.
    const PARADO: &str = "Name:        default
State:       Stopped
CPUs:        5
Memory:      4.0 GiB
Disk:        60.0 GiB  (/Users/x/.local/share/delonix/machines/default/disk.raw)
Image:       debian-13-genericcloud-arm64-20261123-2671.raw
MAC:         3e:c5:1d:a8:37:7a
Address:     -
Provisioned: yes
Engine:      delonix 0.2.1";

    // O que o cliente responde quando não há convidado nenhum.
    const AUSENTE: &str =
        "error: no such machine \"naoexiste\" on this host (`delonix machine init` creates one)";

    #[test]
    fn le_o_convidado_a_correr() {
        let g = parse_status(A_CORRER).expect("devia ler");
        assert_eq!(g.name, "default");
        assert!(g.running);
        assert_eq!(g.cpus, "5");
        assert_eq!(g.memory, "4.0 GiB");
        assert_eq!(g.image, "debian-13-genericcloud-arm64-20261123-2671.raw");
        assert_eq!(g.address.as_deref(), Some("192.168.64.6"));
        assert!(g.provisioned);
        assert_eq!(g.engine, "delonix 0.2.1");
    }

    #[test]
    fn o_disco_vem_sem_o_caminho() {
        // O motor escreve `60.0 GiB  (/caminho/disk.raw)`; a UI quer o tamanho.
        assert_eq!(parse_status(A_CORRER).unwrap().disk, "60.0 GiB");
    }

    #[test]
    fn le_o_convidado_parado_sem_inventar_endereco() {
        let g = parse_status(PARADO).expect("devia ler");
        assert!(!g.running);
        // `-` não é um endereço. Mostrá-lo seria oferecer um alvo que não atende.
        assert_eq!(g.address, None);
        // E o resto continua a ser verdade com ele em baixo — é o que a UI
        // precisa para dizer o que há antes de o arrancar.
        assert_eq!(g.cpus, "5");
        assert_eq!(g.memory, "4.0 GiB");
    }

    #[test]
    fn sem_convidado_nao_ha_convidado() {
        assert_eq!(parse_status(AUSENTE), None);
        assert_eq!(parse_status(""), None);
        // Meio texto não é meio convidado.
        assert_eq!(parse_status("CPUs:        5\nMemory:      4.0 GiB"), None);
    }

    #[test]
    fn so_um_convidado_a_correr_da_endereco() {
        assert_eq!(running_address(A_CORRER), Some("192.168.64.6".parse().unwrap()));
        assert_eq!(running_address(PARADO), None);
        assert_eq!(running_address(AUSENTE), None);
    }
}
