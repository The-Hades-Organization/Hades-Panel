use serde_json::json;

use super::*;

/// As páginas do núcleo com tour no web, menos as ferramentas (Argos, Caronte, Cerberus, Thanatos).
const PAGINAS: &[&str] = &[
    "claude",
    "code",
    "config",
    "docs",
    "extensoes",
    "herdr",
    "jobs",
    "logs",
    "loop",
    "notify",
    "onboard",
    "orchestration",
    "overview",
    "plugins",
    "quality",
    "queue",
    "remote",
    "reviews",
    "usage",
];

#[test]
fn catalogo_traz_todo_tour_do_nucleo_valido() {
    let v: Value = serde_json::from_str(CATALOGO).unwrap();
    let brutos = v["tours"].as_array().unwrap();
    assert_eq!(brutos.len(), catalogo().len(), "algum tour não validou");
    for p in PAGINAS {
        let t = tour(p).unwrap_or_else(|| panic!("sem tour: {p}"));
        assert!(!t.passos.is_empty());
    }
    for fora in ["argos", "caronte", "cerberus", "thanatos", "canvas"] {
        assert!(tour(fora).is_none(), "{fora} é ferramenta");
    }
}

#[test]
fn todo_tour_comeca_no_cabecalho_da_pagina() {
    for t in catalogo() {
        assert_eq!(t.passos[0].id, format!("tour-{}", t.pagina));
    }
}

#[test]
fn previa_so_nas_paginas_que_podem_ficar_vazias() {
    let com: Vec<_> = catalogo()
        .iter()
        .filter(|t| t.previa.is_some())
        .map(|t| t.pagina.as_str())
        .collect();
    assert_eq!(com, ["loop", "orchestration", "plugins", "reviews"]);
}

#[test]
fn registro_recusa_tour_malformado() {
    assert!(tour_de(&json!({"pagina": "x", "passos": []})).is_err());
    let sem_corpo = json!({"pagina": "x", "passos": [{"id": "a", "title": "t"}]});
    assert!(
        tour_de(&sem_corpo)
            .unwrap_err()
            .contains("id, title e body")
    );
    let lado =
        json!({"pagina": "x", "passos": [{"id": "a", "title": "t", "body": "b", "side": "meio"}]});
    assert!(tour_de(&lado).unwrap_err().contains("side"));
    let rep = json!({"pagina": "x", "passos": [
        {"id": "a", "title": "t", "body": "b"}, {"id": "a", "title": "t", "body": "b"}]});
    assert!(tour_de(&rep).unwrap_err().contains("repetido"));
    let ok = json!({"pagina": "x", "passos": [
        {"id": "a", "title": "t", "body": "b", "side": "left", "command": "c", "ref": "r", "fallback": "f"}]});
    let t = tour_de(&ok).unwrap();
    assert_eq!(t.passos[0].lado, Some(Lado::Esquerda));
    assert_eq!(t.passos[0].comando.as_deref(), Some("c"));
    assert!(t.previa.is_none());
}

#[test]
fn previa_anda_com_o_relogio() {
    let agora = T0_MS + 86_400_000;
    let v = json!({
        "iso": "@agora-60000",
        "s": (T0_MS / 1000 - 60) as f64,
        "ms": T0_MS - 1000,
        "custo": 0.42,
        "texto": "@agoraX",
        "lista": [{"pr": 1}],
    });
    let r = remontar(&v, agora);
    assert_eq!(r["iso"], hades_core::journal::iso_ms(agora - 60_000));
    assert_eq!(r["s"], json!(agora / 1000 - 60));
    assert_eq!(r["ms"], json!(agora - 1000));
    assert_eq!(r["custo"], json!(0.42));
    assert_eq!(r["texto"], "@agoraX");
    assert_eq!(r["lista"][0]["pr"], 1);
}

#[test]
fn previa_das_revisoes_tem_datas_de_agora() {
    let agora = 1_800_000_000_000;
    let p = remontar(tour("reviews").unwrap().previa.as_ref().unwrap(), agora);
    let started = p["items"][0]["started"].as_f64().unwrap();
    assert!((agora as f64 / 1000.0 - started - 45.0 * 60.0).abs() < 1.0);
}

#[test]
fn progresso_no_formato_do_local_storage() {
    let mut p = Progresso::ler(r#"{"loop":"seen","queue":"skip","x":"outro"}"#);
    assert_eq!(p.0.len(), 2);
    assert!(!p.novo("loop"));
    assert!(p.novo("reviews"));
    p.marcar("loop", Visto::Pulado);
    assert_eq!(p.0["loop"], Visto::Visto, "pular não desfaz o visto");
    p.marcar("reviews", Visto::Pulado);
    p.marcar("queue", Visto::Visto);
    assert_eq!(
        p.texto(),
        r#"{"loop":"seen","queue":"seen","reviews":"skip"}"#
    );
    assert_eq!(Progresso::ler("lixo"), Progresso::default());
    assert_eq!(Progresso::ler("[1]"), Progresso::default());
}

#[test]
fn corrida_anda_e_conclui() {
    let mut c = Corrida {
        pagina: Some("loop".into()),
        passos: tour("loop").unwrap().passos.clone(),
        indice: 0,
    };
    c.anterior();
    assert_eq!(c.indice, 0);
    assert_eq!(c.contagem(), format!("1 de {}", c.passos.len()));
    while c.proximo() == Avanco::Andou {}
    assert!(c.ultimo());
    assert_eq!(c.proximo(), Avanco::Concluiu);
}

#[test]
fn atalho_do_tour() {
    assert!(abre_tour("?", true, false, true, false, false));
    assert!(abre_tour("/", true, false, true, false, false));
    assert!(!abre_tour("/", false, false, true, false, false));
    assert!(
        !abre_tour("?", true, true, true, false, false),
        "com Ctrl não"
    );
    assert!(
        !abre_tour("?", true, false, false, false, false),
        "sem tour"
    );
    assert!(
        !abre_tour("?", true, false, true, true, false),
        "já rodando"
    );
    assert!(!abre_tour("?", true, false, true, false, true), "digitando");
    assert_eq!(tecla_tour("escape", false), Some(TeclaTour::Fechar));
    assert_eq!(tecla_tour("right", false), Some(TeclaTour::Proximo));
    assert_eq!(tecla_tour("left", true), None);
}

#[test]
fn popover_no_lado_que_cabe() {
    let a = Ret {
        x: 100.0,
        y: 100.0,
        w: 200.0,
        h: 50.0,
    };
    // embaixo cabe
    assert_eq!(
        posicao(Some(a), 300.0, 100.0, 1000.0, 800.0, None),
        (50.0, 162.0)
    );
    // pede cima, não cabe: cai para baixo
    assert_eq!(
        posicao(Some(a), 300.0, 100.0, 1000.0, 800.0, Some(Lado::Cima)),
        (50.0, 162.0)
    );
    // pede direita, cabe
    assert_eq!(
        posicao(Some(a), 300.0, 100.0, 1000.0, 800.0, Some(Lado::Direita)),
        (312.0, 75.0)
    );
    // sem alvo: centro
    assert_eq!(
        posicao(None, 300.0, 100.0, 1000.0, 800.0, None),
        (350.0, 350.0)
    );
    // alvo do tamanho da tela: rodapé
    let alto = Ret {
        x: 0.0,
        y: 0.0,
        w: 1000.0,
        h: 800.0,
    };
    assert_eq!(
        posicao(Some(alto), 300.0, 100.0, 1000.0, 800.0, None),
        (350.0, 688.0)
    );
    assert_eq!(largura(300.0), 276.0);
    assert_eq!(largura(2000.0), POPOVER_MAX);
}

#[test]
fn uniao_e_veu() {
    let r = |x, y, w, h| Ret { x, y, w, h };
    assert_eq!(uniao(&[]), None);
    assert_eq!(
        uniao(&[r(10.0, 10.0, 10.0, 10.0), r(50.0, 5.0, 10.0, 10.0)]),
        Some(r(10.0, 5.0, 50.0, 15.0))
    );
    assert_eq!(veu(None, 100.0, 50.0, 2.0), vec![r(0.0, 0.0, 100.0, 50.0)]);
    let v = veu(Some(r(10.0, 10.0, 20.0, 20.0)), 100.0, 50.0, 2.0);
    let area: f32 = v.iter().map(|x| x.w * x.h).sum();
    assert_eq!(area, 100.0 * 50.0 - 24.0 * 24.0);
}

#[test]
fn tour_geral_passa_por_tres_paginas() {
    let g = tour_geral();
    let rotas: Vec<_> = g.iter().filter_map(|p| p.rota).collect();
    assert_eq!(rotas, ["overview", "loop", "onboard"]);
}

/// Passos sem elemento no app nativo: o tour centraliza o popover e mostra o `fallback` do passo.
/// `config-indice`: as Configurações nativas não têm o índice lateral das seções. `herdr-aviso`: o terminal nativo
/// não tem a trava `HADES_TERMINAL` do navegador.
const SEM_ALVO: &[&str] = &["config-indice", "herdr-aviso"];

/// Os textos entre aspas do código (comentário `//` fora), quebrados em palavras: `ancora("a b", ..)` dá `a` e `b`.
fn palavras_entre_aspas(fonte: &str, out: &mut std::collections::HashSet<String>) {
    for linha in fonte.lines() {
        let t = linha.trim_start();
        if t.starts_with("//") {
            continue;
        }
        for (i, trecho) in linha.split('"').enumerate() {
            if i % 2 == 1 {
                out.extend(trecho.split_whitespace().map(str::to_owned));
            }
        }
    }
}

fn fontes(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            fontes(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let nome = p.file_name().unwrap().to_string_lossy().into_owned();
            // o próprio tour e os testes não contam como âncora
            if !nome.starts_with("tours") && !nome.ends_with("tests.rs") {
                out.push(p);
            }
        }
    }
}

#[test]
fn todo_passo_tem_ancora_no_codigo() {
    let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut arquivos = Vec::new();
    fontes(&raiz, &mut arquivos);
    let mut ids = std::collections::HashSet::new();
    for a in &arquivos {
        palavras_entre_aspas(&std::fs::read_to_string(a).unwrap(), &mut ids);
    }
    let mut faltam = Vec::new();
    for t in catalogo() {
        for p in &t.passos {
            if !SEM_ALVO.contains(&p.id.as_str()) && !ids.contains(&p.id) {
                faltam.push(format!("{}: {}", t.pagina, p.id));
            }
        }
    }
    assert!(faltam.is_empty(), "passos sem âncora no app: {faltam:#?}");
}

#[test]
fn popover_fica_na_janela_com_o_alvo_fora_dela() {
    // alvo inteiro abaixo da dobra: "em cima" caberia na conta, mas cairia fora da janela
    let abaixo = Ret {
        x: 100.0,
        y: 1500.0,
        w: 400.0,
        h: 300.0,
    };
    let (_, y) = posicao(Some(abaixo), 300.0, 100.0, 1000.0, 800.0, None);
    assert!(y + 100.0 <= 800.0, "y = {y}");
    let acima = Ret {
        y: -900.0,
        ..abaixo
    };
    let (_, y) = posicao(Some(acima), 300.0, 100.0, 1000.0, 800.0, None);
    assert!(y >= 0.0, "y = {y}");
}
