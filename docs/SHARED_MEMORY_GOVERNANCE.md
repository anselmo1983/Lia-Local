# Governança de RAM e VRAM entre Lia Local e Lia Studio

## Escopo e autoridade

No perfil gerenciado do Omarchy, Lia Local e Lia Studio compartilham uma GPU e a RAM do host. O Fabric é a autoridade de admissão e residência dos modelos de linguagem; o Studio gerencia o ciclo de vida dos seus próprios renders. Ambos respeitam a mesma trava exclusiva. Nenhum dos dois encerra o processo do outro para reivindicar recursos.

Esta é uma política do perfil gerenciado, não um comportamento que o binário Lia Local impõe a qualquer provedor, instalação ou programa externo.

| Situação | Comportamento esperado |
| --- | --- |
| Inferência ativa | O Studio mantém o pedido na fila. Não descarrega o modelo usado pela requisição. |
| Inferência concluída com confirmação | O Fabric inicia o descarregamento nativo antes de devolver a trava; não há retenção programada do modelo entre requisições. |
| Render ativo | A Lia Local tenta adquirir a trava por um tempo limitado. Quando a espera expira, o gateway informa indisponibilidade sem interromper o render. |
| Render encerrado | O Studio encerra o worker próprio ou o processo temporário da imagem. A próxima requisição da Lia Local volta a passar pela admissão normal. |
| Liberação não confirmada | O Fabric não anuncia a liberação como verificada; a nova admissão pode ficar em `HOLD` até a reconciliação. |

Uma janela de conversa aberta não equivale a inferência ativa. Descarregar automaticamente significa que o próximo pedido pode ter um início a frio. A meta é **zero RAM ou VRAM atribuível aos modelos e workers governados quando o descarregamento é confirmado**, não zero de uso global. Cache recuperável do sistema operacional, GPU do desktop e programas externos não são removidos nem usados como prova de memória reservada pelos dois produtos.

## Contrato operacional

- **Observar** via `GET /v1/resources` no Fabric. Diferencie estado do gateway, estado da trava, memória física do host e memória atribuível aos runtimes governados. A indicação `FREE_AT_SAMPLE` é uma amostra, não uma promessa de admissão.
- **Liberar** sob demanda via `POST /v1/resources/release` no Fabric. A aceitação do pedido não é a execução nem a comprovação física. Não use o endpoint para interromper uma tarefa ativa.
- **Contenção**: o gateway pode retornar HTTP 503 com `FABRIC_SHARED_RESOURCES_BUSY`; a interface cliente pode apresentar isso como mensagem de indisponibilidade. Aguarde o trabalho ativo terminar antes de pedir inferência outra vez. `UNKNOWN_GPU_OWNER` indica que a disponibilidade estável exigida para iniciar a inferência não foi confirmada, não que um processo intruso foi identificado.
- **Modo Studio explícito**: uma reserva lógica de admissão, quando habilitada pelo operador, é distinta de RAM/VRAM fisicamente ocupada. O fluxo automático não solicita essa reserva.

## Como homologar sem interromper trabalho

1. Em ambiente autorizado, registre a linha de base: RAM disponível, VRAM livre e memória/PIDs atribuíveis aos runtimes. Confira que não há tarefas de terceiros em andamento.
2. Dispare uma inferência pela interface da Lia Local. Enquanto ela estiver ativa, submeta um render pela interface do Studio; verifique que o pedido ficou na fila, sem preempção.
3. Confirme a resposta da inferência, o descarregamento atribuído ao Fabric e o início do render. Durante o render, peça inferência uma vez e verifique a espera ou a indisponibilidade explícita, sem interrupção do render.
4. Confirme que a mídia foi entregue, que o processo do render saiu e que outra inferência respondeu. Compare as medições atribuíveis antes/depois e o estado final da trava.
5. Relate separadamente testes simulados, proteção contra preempção e validação física. Só encerre a homologação quando as duas direções do fluxo tiverem evidência; uma negação de admissão não comprova uma execução bem-sucedida.

A política foi implantada para esse perfil; a homologação física bilateral completa ainda não está registrada neste repositório. Referência para contribuições: [governança GitOps](GITOPS_GOVERNANCE.md).
