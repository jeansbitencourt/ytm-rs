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
YTM-RS" executa `ytm-rs launch` (argv direto, sem shell), que não inicia reprodução. O
comando procura um terminal no ambiente da sessão: `YTM_TERMINAL`/`[general] terminal`,
`TERMINAL`, `xdg-terminal-exec`, o terminal nativo do GNOME (Ptyxis, Console ou Terminal) e
alternativas conhecidas. Se um terminal sair durante a inicialização, tenta o próximo. Se todos
falharem, a notificação da sessão lista os terminais tentados e o botão mostra um aviso.

## Instalação manual

Requer o `ytm-rs` instalado (e no `PATH` da sessão, ou em `~/.local/bin`).

```sh
cd applets/gnome
./build.sh pack        # gera dist/ytm-rs@jeansbitencourt.github.io.shell-extension.zip
gnome-extensions install --force dist/ytm-rs@jeansbitencourt.github.io.shell-extension.zip
gnome-extensions enable ytm-rs@jeansbitencourt.github.io
```

`build.sh pack` precisa de `msgfmt`, fornecido pelo pacote `gettext`, tanto com
`gnome-extensions pack` quanto com o empacotamento alternativo via `zip`. Se o
`msgfmt` não estiver no `PATH`, o comando para antes de empacotar e mostra uma dica
de instalação para apt, dnf ou pacman. O build nunca instala pacotes do sistema.

Comandos de instalação sugeridos e verificação dos nomes dos pacotes:

| Gerenciador | Comando sugerido | Situação do nome do pacote |
| --- | --- | --- |
| apt | `sudo apt install gettext` | Não verificado em Ubuntu 26.10; aguarda o teste do `pack` pelo dono com `gettext` instalado |
| dnf | `sudo dnf install gettext` | Verificado em Fedora 45 |
| pacman | `sudo pacman -S --needed gettext` | Verificado no pacote atual do Arch Linux |

O nome `gettext` está verificado nas listas oficiais de arquivos do
[Fedora 45](https://packages.fedoraproject.org/pkgs/gettext/gettext/fedora-45.html)
e [Arch Linux](https://archlinux.org/packages/core/x86_64/gettext/files/). A dica para
Ubuntu 26.10 só será marcada como verificada depois que `pack` passar no notebook do
dono com `gettext` instalado. Outros lançamentos não foram verificados.

Para preparar o teste manual de um alvo ainda não aprovado, por exemplo GNOME Shell
50 ou 51, gere um ZIP de teste com `--test-shell-version`. O ZIP declara apenas a
versão escolhida em `shell-version`; o `metadata.json` versionado não muda e
continua declarando somente 45–49. Esses pacotes servem apenas para o teste do dono
e não devem ser distribuídos como versões suportadas. Como o preflight do instalador
usa o `metadata.json` versionado e deve recusar alvos ainda não aprovados, instale o
ZIP de teste diretamente com `gnome-extensions install --force` e habilite-o com
`gnome-extensions enable`.

```sh
./build.sh pack --test-shell-version 50
gnome-extensions install --force dist/ytm-rs@jeansbitencourt.github.io.shell-extension.zip
gnome-extensions enable ytm-rs@jeansbitencourt.github.io
```

Para testar o GNOME Shell 51, troque `50` por `51` no comando `pack`.

Em **Wayland** o GNOME Shell só descobre extensões novas no início da sessão: se o
`enable` disser que a extensão não existe, **encerre a sessão e entre novamente**. Não
reinicie o Shell em Wayland. Em X11, `Alt+F2`, `r` também funciona. Para remover:
`gnome-extensions disable ytm-rs@jeansbitencourt.github.io` e
`gnome-extensions uninstall ytm-rs@jeansbitencourt.github.io`.

Se algo falhar, veja `journalctl --user -b -g ytm-rs` / `journalctl -f /usr/bin/gnome-shell`
e abra uma issue informando a versão do GNOME Shell. A extensão não desabilita a
validação de compatibilidade do Shell.

## Desenvolvimento

```sh
./build.sh check   # sintaxe, testes node, msgfmt, smoke test D-Bus com gjs (o que existir)
./build.sh pot     # regenera po/*.pot e faz msgmerge nos .po
```

`check` valida os arquivos `.po` quando `msgfmt` estiver disponível; `pack` exige
`msgfmt` para gerar as traduções incluídas no ZIP.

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

### Revisão da API do GNOME Shell 51

- O [guia de portabilidade do GNOME Shell 51](https://gjs.guide/extensions/upgrading/gnome-shell-51.html)
  não aponta mudanças relevantes para `metadata.json`; ele informa que a propriedade
  `vertical` de widgets `St` foi removida. O `St.BoxLayout` do popup foi atualizado
  para usar `orientation: Clutter.Orientation.VERTICAL`.
- O `disable()` da extensão é síncrono, como requerido. A ligação direta de
  `key-press-event` continua compatível, mas está obsoleta; o guia diz que ainda
  funciona no Shell 51 e recomenda migrar para controladores de eventos em uma
  mudança futura.
- A [nota de versão do GNOME 51](https://release.gnome.org/51/) não lista outra
  mudança de API de extensões aplicável a este código.
- Essa revisão e os testes automatizados não verificam inicialização dentro do
  Shell, aparência/interação do popup, instalação/habilitação real ou controles
  em uma sessão GNOME 51. Esses pontos continuam pendentes do teste manual do dono.

- Testes unitários em node da lógica pura (`tests/lib.test.mjs`).
- `extension.js` carregado em node com módulos `gi://`/`resource://` simulados
  (`tests/extension-stub.test.mjs`): estados, texto puro, ciclo enable/disable e
  ausência de timers/handlers remanescentes. Os fakes só modelam o formato da API.
- `client.js` rodando em `gjs` real contra um daemon falso num barramento de sessão
  privado (`tests/gjs/client-smoke.js`).
- `cover.js` com uma captura real de imagem https (`tests/gjs/cover-net.js`, manual).

Não verificado: renderização no Shell, tema/escala, comportamento do popup, sliders,
`gnome-extensions pack/install/enable`, qualquer versão do GNOME Shell.
