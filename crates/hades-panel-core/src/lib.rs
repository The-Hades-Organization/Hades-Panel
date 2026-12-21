//! Leitores do núcleo do painel do Hades sobre o `hades-core`, sem gpui: só disco e `/proc`.

pub mod ambiente;
pub mod amostra;
pub mod chat;
pub mod config;
pub mod consumo;
pub mod disco;
pub mod docs;
pub mod env;
pub mod fila;
pub mod gestao;
pub mod github;
pub mod herdr;
pub mod herdr_acoes;
pub mod herdr_socket;
pub mod jobs;
pub mod leitura;
pub mod logs;
pub mod orquestracao;
pub mod qualidade;
pub mod remoto;
pub mod revisoes;
pub mod revisoes_loop;
pub mod rtk;
pub mod vivo;

#[cfg(test)]
mod teste_vivo;

pub use env::PanelEnv;
