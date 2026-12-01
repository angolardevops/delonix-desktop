//! `delonix-fake-node` — põe o nó falso a servir, para desenvolver sem um nó.
//!
//!   delonix-fake-node [/caminho/do/socket]
//!
//! Sem argumento, serve em `/tmp/delonix-fake.sock`. Aponte-lhe o desktop com
//! `DELONIX_NODE_API_ADDR=unix:///tmp/delonix-fake.sock`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(unix)]
    {
        let path = std::env::args()
            .nth(1)
            .unwrap_or_else(|| "/tmp/delonix-fake.sock".to_string());
        let running = delonix_fake_node::serve_at(path.into())?;
        println!("nó falso a servir em unix://{}", running.socket().display());
        println!("aponte o desktop com:");
        println!(
            "  DELONIX_NODE_API_ADDR=unix://{}",
            running.socket().display()
        );
        println!("Ctrl-C para parar.");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    #[cfg(not(unix))]
    {
        // Não é "impossível", é "não há caminho por aqui": o falso serve um
        // socket Unix, que esta plataforma não tem. O caminho que existe para
        // um Windows é `tcp://` com TLS mútuo, contra um nó a sério.
        Err("o nó falso serve um socket Unix, que esta plataforma não tem".into())
    }
}
