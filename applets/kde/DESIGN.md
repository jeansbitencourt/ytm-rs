# Plasmoid KDE Plasma 6: decisões de design

Status: **EXPERIMENTAL**. Escrito sem acesso a uma sessão Plasma; nada aqui foi executado
dentro do plasmashell. Ver "Incertezas" abaixo.

## Mecanismo de comunicação

QML puro no Plasma 6 não fala D-Bus arbitrário (sem `QDBusInterface` exposto ao QML). Escolhas:

| Necessidade | Fonte | Observação |
|---|---|---|
| Estado inteiro (status, faixa, progresso, volume, favorito, `tui_open`) | `ytm-rs ctl waybar` (JSON legado) | Lê `status.json`; **não inicia o daemon**. Único comando seguro para detectar OFFLINE. |
| play/pause, next, prev, stop, like, volume | `ytm-rs ctl toggle\|next\|prev\|stop\|like\|volume <0-100>` | Só habilitados com daemon online (esses comandos iniciariam o daemon se ele não existisse). |
| Abrir TUI | `ytm-rs launch` | Não inicia reprodução. Desabilitado quando `tui_open` é `true` (ver abaixo). |
| Seek | MPRIS via `Plasma5Support.DataSource` engine `mpris2`, fonte `ytmrs`, operação `SetPosition` | Só instanciado com o popup aberto; exige `CanSeek` verdadeiro. |

Não usamos `ytm-rs ctl status`: ele chama `ensure_daemon_running` e iniciaria o daemon só para
descobrir que ele está offline.

Mapeamento do contrato privado (`docs/desktop/dbus-api.md`) para esta implementação:
`GetState` -> `ctl waybar`; `ToggleLike` -> `ctl like`; `SetVolume` -> `ctl volume`;
`OpenTui` -> `launch`; `capabilities` -> só `seek` é consultado (via MPRIS `CanSeek`; as demais
capacidades são assumidas quando o daemon está online, pois o JSON legado não as expõe);
`revision`/`StateChanged`/`NameOwnerChanged` não são usados (sem D-Bus direto; o "offline"
é inferido por `daemon_running` falso ou `updated_at_ms` com mais de 6 s, igual ao Omarchy).

### Execução de comandos

O engine `executable` do Plasma recebe **uma string** e a executa via shell (não há argv).
Mitigação:
* a string é sempre montada por `Lib.buildCommand` (`lib.js`) a partir de uma tabela fixa de ações;
* a única parte variável é o caminho do binário (configurável, validado por
  `Lib.isSafeCommand`: `^(~/)?[A-Za-z0-9_./+-]+$`, sem espaços/aspas/`$`/`;`, senão volta para `ytm-rs`)
  e o volume, forçado a inteiro 0..100;
* nenhum metadado (título, artista, URL...) entra em qualquer comando.

Chamadas repetidas com a *mesma* string enquanto a anterior ainda roda são ignoradas pelo engine
(aceito: os comandos duram milissegundos).

### Polling (`Lib.pollInterval`)

Cada poll é um processo `ytm-rs ctl waybar`. Popup aberto: 1 s. Popup fechado: 5 s tocando/carregando,
10 s nos demais. Offline: 5 s (popup aberto) ou 10 s. Após uma ação, um refresh extra em 250 ms
(2 s após `launch`). A posição é interpolada localmente (timer de 1 s) **só** com popup aberto e tocando,
ancorada em `updated_at_ms`; o daemon regrava o arquivo a cada 2 s. O relógio usado é `Date.now()`
(QML não tem relógio monotônico); o desvio é limitado a 6 s entre polls.

### Cliques e UI

* Clique primário: abre/fecha o popup (convenção do Plasma). Botão do meio: play/pause (só online).
  Menu de contexto do widget (`Plasmoid.contextualActions`): play/pause, próxima, anterior, parar, abrir.
* Compacto: apenas o ícone (mesmo layout em painel horizontal/vertical), `Plasmoid.status = ActiveStatus`
  (ícone permanente), tooltip (`toolTipMainText/SubText`) e `Accessible.name/description`, foco por teclado.
  Offline também escurece o ícone, mas o texto do tooltip é o indicador acessível.
* Cores e ícones vêm de `Kirigami.Theme` e do tema de ícones (Breeze); nenhuma cor fixa.
* Todo texto de metadado é `Text.PlainText`, truncado em `lib.js` (120/100/100/180) e com `elide`.
  Nos tooltips, `<` e `>` são trocados por aspas angulares simples, porque a interpretação rich/plain
  do tooltip varia conforme a versão do Plasma.
* Capa: só `https://` sem credenciais (`Lib.safeCoverUrl`), `Image` assíncrono, `cache: true`,
  `sourceSize` 256x256, e só carregada com o popup aberto. O limite de 2 MiB do contrato **não** é
  imposto (o `Image` do QML não permite); o `sourceSize` apenas limita a memória decodificada.
* `ytm-rs launch` só foca janelas no Hyprland; em outros desktops abre um terminal novo. Por isso o botão
  "Abrir" fica desabilitado enquanto `tui_open` for `true`. Quando o `launch` aprender a focar no KDE, basta
  mudar `Lib.canOpenTui`.

### i18n

Textos originais em inglês via `i18n()`; `po/pt_BR.po` traduz. `build.sh` compila para
`contents/locale/pt_BR/LC_MESSAGES/plasma_applet_io.github.jeansbitencourt.ytmrs.mo`.
`tools/extract-messages.sh` regenera o `.pot` e faz merge.

## Incertezas (não verificadas contra um Plasma 6 real)

1. Nome dos módulos: `org.kde.plasma.plasma5support` (`DataSource`), `org.kde.plasma.plasmoid`,
   `org.kde.plasma.core` (`PlasmaCore.Action`, `Types`), `org.kde.plasma.components`, `org.kde.kirigami`,
   `org.kde.kcmutils` (`SimpleKCM`), `org.kde.plasma.configuration` (`ConfigModel`).
2. A existência do engine `mpris2` no Plasma 6 usado: o applet de mídia do Plasma 6 usa
   `org.kde.plasma.private.mpris` (privado, instável), e não sabemos se o engine continua distribuído.
   Se faltar, `MprisSeek.qml` não carrega ou `player` fica vazio e a barra de seek simplesmente não aparece.
3. Parâmetro `microseconds` da operação `SetPosition` e nome da fonte (`ytmrs`) no engine `mpris2`.
4. Local das traduções no pacote (`contents/locale/<lang>/LC_MESSAGES/plasma_applet_<Id>.mo`) e o domínio
   `plasma_applet_<Id>` esperado pelo `i18n()`.
5. `kpackagetool6 --type Plasma/Applet --install|--upgrade|--remove` (ver README).
6. Layout/tamanhos do popup e do ícone em painéis finos ou verticais.

## Fase futura: ponte QtDBus (não implementada)

`applets/kde/bridge/`: plugin QML C++ pequeno (`QDBusConnection::sessionBus()`, `QDBusServiceWatcher` em
`io.github.jeansbitencourt.YtmRs`, `GetState`/`StateChanged` com descarte por `revision`, `ToggleLike`,
`OpenTui`, `SetVolume`, MPRIS `Seek`/`SetPosition` e `capabilities` reais). Eliminaria o polling e os processos
por poll, e permitiria usar `capabilities` de verdade. Fica de fora porque exige compilar e testar contra
Qt/Plasma, o que não foi possível aqui.
