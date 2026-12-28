# Design: do menu à tela de carregamento (host do GameLoadingState)

**Intenção.** Primeiro host real depois do menu: o port passa a mostrar a tela de carregamento do jogo, base para
ligar depois o carregamento do mundo e o `IngameState`.

## Medido em 2026-12-07 (Linux, `MenuSession` no menu principal)

O clique em Tutorial ou Continuar não chega ao `forceChangeState`. Cada chamada testada com `pcall`:

- Falham: `LoadingQueueState.new`, `ActiveMods.getById` (classe ausente), `SandboxOptions.resetToDefault`,
  `IsoWorld.setGameMode`/`getWorld`/`getWorldVersion`, `createWorld`, `doTutorial`, `checkSavePlayerExists`.
- Respondem: `GameWindow.doRenderEvent`, `deleteAllGameModeSaves`.
- UNKNOWN: o efeito de `forceChangeState` (a função existe, mas não houve estado para passar a ela) e o que mais falta
  depois das funções acima.

## Abordagens

1. **Entrada de desenvolvimento primeiro (escolhida):** `--menu --loading` força o `LoadingQueueState`, sem passar
   pelo Lua de iniciar partida. A tela aparece cedo; o clique real vem na etapa 2.
2. Portar antes as funções do Lua: o clique funciona de verdade, mas nada novo aparece até a última delas, e a lista
   completa é desconhecida.
3. Atalhos falsos em Lua (como o `PREVIEW_SHIM`) para o clique "funcionar": esconde o que falta. Descartada.

## Etapa 1 (este design)

- `MenuState` ganha `LoadingQueue` e `GameLoading`; o `MenuSession` roda os dois estados já portados, em um jogador.
- Novo `lua/loading_host.rs`: `impl GameLoadingHost for MenuSession`.
  - Reais: texto, fontes, texturas, retângulos, fades, tradução, mouse e teclado, relógio, sorteio das dicas, eventos
    Lua.
  - Carregamento do mundo (`IsoWorld.init`, física, chat, save, objetos globais): não faz nada e registra
    `not ported: <membro>` uma vez. Sons: idem.
  - Multiplayer: respostas de um jogador (`client` e `server` falsos).
- A thread de carregamento roda na thread do jogo.
- Quando o estado pedir o `IngameState`, a sessão registra o aviso e fica na tela de carregamento.
- `zomboid-client --menu --loading [--shot …]`.

**Pronto quando:** um teste do port leva o menu até o `GameLoading` e vê texto na fila de sprites; um screenshot em
`screenshots/` mostra a tela; os oráculos `gameloading`, `gamestates` e `loadingqueue` seguem idênticos; o
COMPATIBILITY.md diz o que é stub.

**Não afirma:** que a tela é igual à do jogo (sem comparação de pixels) nem que algo do mundo foi carregado.

## Etapa 2 (design próprio depois)

O clique real em Continuar: `ActiveMods`, `getSaveInfo`, os métodos do `IsoWorld`, `checkSavePlayerExists`,
`LoadingQueueState.new`, `forceChangeState`.
