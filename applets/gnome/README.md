# YTM-RS para GNOME Shell (EXPERIMENTAL)

> **Status: experimental e NÃO testado em uma sessão real do GNOME Shell.**
> O código foi escrito contra a API ESM de extensões (GNOME Shell 45+) e validado
> apenas fora do Shell (veja "O que foi verificado"). Nenhuma versão listada em
> `metadata.json` (`45`–`49`) foi testada; elas representam apenas as versões cuja
> API de extensões em ESM é a mesma. Não há garantia de funcionamento em
> Ubuntu, Fedora ou qualquer outra distribuição.

Extensão `ytm-rs@jeansbitencourt.github.io`: ícone permanente no painel superior com
estados (offline, parado, carregando, tocando, pausado, erro) e um popup com capa,
título/artista/álbum, progresso, anterior/play-pause/próxima, favorito, volume,
"Abrir YTM-RS" e "Parar reprodução". A barra de progresso só aceita seek quando o
daemon anuncia a capacidade `seek`.

Ela fala apenas com o daemon pelo D-Bus de sessão
(contrato em [`docs/desktop/dbus-api.md`](../../docs/desktop/dbus-api.md)): controles
de reprodução via MPRIS (`org.mpris.MediaPlayer2.ytmrs`), estado, favorito, volume e
`OpenTui` via API privada. Com o daemon fora do ar ela mostra "Offline" e "Abrir
YTM-RS" executa `ytm-rs launch` (argv direto, sem shell), que não inicia reprodução.

## Instalação manual

Requer o `ytm-rs` instalado (e no `PATH` da sessão, ou em `~/.local/bin`).

```sh
cd applets/gnome
./build.sh pack        # gera dist/ytm-rs@jeansbitencourt.github.io.shell-extension.zip
gnome-extensions install --force dist/ytm-rs@jeansbitencourt.github.io.shell-extension.zip
gnome-extensions enable ytm-rs@jeansbitencourt.github.io
```

`build.sh pack` usa `gnome-extensions pack` quando existir e, caso contrário, `zip`
(+ `msgfmt` para as traduções).

Em **Wayland** o GNOME Shell só descobre extensões novas no início da sessão: se o
`enable` disser que a extensão não existe, **encerre a sessão e entre novamente**. Não
reinicie o Shell em Wayland. Em X11, `Alt+F2`, `r` também funciona. Para remover:
`gnome-extensions disable ytm-rs@jeansbitencourt.github.io` e
`gnome-extensions uninstall ytm-rs@jeansbitencourt.github.io`.

Se algo falhar, veja `journalctl --user -b -g ytm-rs` / `journalctl -f /usr/bin/gnome-shell`
e abra uma issue informando a versão do GNOME Shell. A extensão não desabilita a
validação de versão do Shell (`disable-extension-version-validation`).

## Desenvolvimento

```sh
./build.sh check   # sintaxe, testes node, msgfmt, smoke test D-Bus com gjs (o que existir)
./build.sh pot     # regenera po/*.pot e faz msgmerge nos .po
```

Arquivos:

- `lib.js`: lógica pura (formatação, sanitização, validação de URL, revisão, backoff, interpolação).
- `client.js`: cliente D-Bus assíncrono (watch de nome, `GetState`, `StateChanged`, backoff, comandos).
- `cover.js`: carregador de capas (https, limite de 2 MiB, cache LRU, sem refetch).
- `extension.js`: UI (`PanelMenu.Button`, `PopupMenu`) e ciclo `enable()`/`disable()`.
- `po/`: `.pot`, `pt_BR.po`, `en.po` (domínio gettext = UUID; `gettext` importado de `extension.js`).

Limitações conhecidas: o painel do GNOME não tem tooltip padrão, então o rótulo é
exposto apenas como `accessible_name` do botão (e no cabeçalho do popup); a navegação
por teclado dos sliders (encaminhamento de `key-press-event`) e o estilo "somente
leitura" da barra de progresso (`-slider-handle-radius`) não foram verificados.

## O que foi verificado (fora do GNOME Shell)

- Testes unitários em node da lógica pura (`tests/lib.test.mjs`).
- `extension.js` carregado em node com módulos `gi://`/`resource://` simulados
  (`tests/extension-stub.test.mjs`): estados, texto puro, ciclo enable/disable e
  ausência de timers/handlers remanescentes. Os fakes só modelam o formato da API.
- `client.js` rodando em `gjs` real contra um daemon falso num barramento de sessão
  privado (`tests/gjs/client-smoke.js`).
- `cover.js` com uma captura real de imagem https (`tests/gjs/cover-net.js`, manual).

Não verificado: renderização no Shell, tema/escala, comportamento do popup, sliders,
`gnome-extensions pack/install/enable`, qualquer versão do GNOME Shell.
