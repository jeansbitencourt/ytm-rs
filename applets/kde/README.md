# YTM-RS para KDE Plasma 6 (plasmoid)

> **EXPERIMENTAL.** Não foi testado em um Plasma real (nem com `plasmoidviewer`). Não afirma compatibilidade
> com nenhuma versão do Plasma até que a matriz de testes do plano seja executada.

ID: `io.github.jeansbitencourt.ytmrs`. Mostra estado e controles do daemon do YTM-RS em um ícone de painel com popup
(capa, título/artista/álbum, progresso, anterior/play-pause/próxima, favorito, volume, abrir TUI, parar; seek só quando
o MPRIS informa `CanSeek`). Requer o `ytm-rs` instalado. Detalhes e decisões: [DESIGN.md](DESIGN.md).

## Uso do mouse

* Clique: abre/fecha o popup (padrão do Plasma).
* Botão do meio: play/pause (só com o daemon ativo; nunca inicia o daemon).
* Botão direito: menu do Plasma, com play/pause, próxima, anterior, parar e abrir.

## Construir e instalar

```sh
./build.sh                      # gera dist/ytm-rs.plasmoid (precisa de jq; msgfmt para traduções; zip ou python3)
kpackagetool6 --type Plasma/Applet --install dist/ytm-rs.plasmoid
kpackagetool6 --type Plasma/Applet --upgrade dist/ytm-rs.plasmoid   # atualizar
kpackagetool6 --type Plasma/Applet --remove io.github.jeansbitencourt.ytmrs
```

Depois adicione "YTM-RS" pelo seletor de widgets (clique direito no painel > Adicionar widgets). O instalador do
projeto não edita configuração de painel. As flags acima seguem a documentação do KDE; não foram executadas aqui.
Para testar sem instalar: `plasmoidviewer -a package` (pacote `plasma-sdk`).

Se o plasmashell não encontrar `ytm-rs` no `PATH` (ex.: `~/.cargo/bin`), configure o caminho em
Configurar YTM-RS > Geral (apenas letras, dígitos e `_ . / + -`, sem espaços; `~/` inicial permitido).

## Desenvolvimento

```sh
node --test tests/*.test.mjs    # lógica pura (lib.js) + checagens estáticas do pacote
tools/extract-messages.sh       # atualiza po/*.pot e faz merge em po/*.po
```
