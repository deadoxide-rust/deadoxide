# Design: IsoWorld.init atrás de um host (a carga ler o save)

**Intenção.** Decisão do doc "Zomboid-rs: próximo estado a portar" (2026-12-07): a carga do Continuar passa a ler o
save de verdade, como primeira fatia do `IsoWorld.init` (`decompiled/zombie/iso/IsoWorld.java`, ~750 linhas).

## Medido antes (2026-12-07)

- `GameLoadingState`'s loader chama `iso_world_init` no host; o `MenuSession` só registra `not ported: iso.IsoWorld.init`.
- Já portados isoladamente, cada um com oráculo: `readWorldVersion` e a leitura de `map_ver.bin`
  (`iso/world_version.rs`), `WorldGenParams.load`, `IsoMetaGrid.CreateStep1`/`CreateStep2`, as tile definitions,
  `GameTime.load`, `IsoMetaGrid.load` (`map_meta.bin`).
- `IsoWorld.init` em si: nada portado. Não roda num servidor de teste sem janela inteira; o oráculo é um probe próprio.

## Abordagem (a dos estados: IngameState, GameLoadingState)

1. **Etapa A — o fluxo.** `zombie::iso::world_init::init(world, host)` porta o `init` literal: ordem, ramos de
   cliente/servidor/tutorial, as leituras de `map_ver.bin`, `id_manager_data.bin` e `important_area_data.bin`, os
   estáticos que ele escreve (`Core.gameMap`, `IsoChunkMap.worldXa`…, `IsoWorld.worldX/worldY`). Tudo fora da
   classe é uma chamada nomeada ao host (`h.call("iso.IsoMetaGrid.CreateStep2")`), como no `IngameHost`.
   - Oráculo `worldinit`: `WorldInitProbe` carrega o `IsoWorld` ORIGINAL num class loader filho e redireciona, por
     bytecode, toda chamada que sai do `init` (e do `readWorldVersion`, que roda de verdade) para um registro com os
     argumentos; os arquivos do save são reais, num diretório temporário por caso. `pz-dump worldinit` faz o mesmo
     com o port. `tests/worldinit_cases.txt`: um jogador (save novo, save com jogador vivo, sem `map_ver.bin`,
     `map_ver.bin` curto), tutorial, cliente, servidor, falha de checagem de scripts.
2. **Etapa B — a carga real.** O `MenuSession` implementa o host com os ports existentes, em ordem: versão do mundo,
   mapa do save (`Core.gameMap`), `WorldGenParams.load`, `CreateStep1`, `GameTime.load` (`map_t.bin`), `CreateStep2`,
   `IsoMetaGrid.load` (`map_meta.bin`). O resto continua `not ported: <membro>` uma vez.

**Pronto quando:** `sh tools/oracle.sh worldinit` idêntico (Windows; Linux depois); o teste do `MenuSession` clica
Continuar num save e vê o mapa, a versão e o meta grid do save; COMPATIBILITY.md diz o que é stub.

**Não afirma:** que o mundo aparece (células, jogador e streaming ficam para depois), nem o efeito das chamadas do
host que só são registradas.
