# Mapa documental e de evidências — Lia Local

## Identidade e escopo

Fork de `sigoden/aichat`, com CLI/REPL e Web UI próprios. O fork não é a fonte da PWA do Lia OS Local. A existência de uma release não atesta instalação atual em nenhum host.

Linha de base da conferência documental: `main@2f0284bdcd4432c7bc4b9f3da7d6bcd358651b09`. Este mapa não atesta runtime, disponibilidade, homologação nem certificação externa e não altera a hierarquia dos documentos de produto.

| Área do padrão | Fonte canônica ou lacuna |
| --- | --- |
| Governança e operating model | Este mapa define o handoff documental. Dono de cada controle deve constar da evidência, sem atribuição por inferência. |
| Produto, PRD e roadmap | [Contrato da Web UI](../LIA_WEB_UI_LIFECYCLE.md). PRD e roadmap próprios não demonstrados na revisão. |
| Arquitetura, componentes e orquestração | [Arquitetura e operação](../ARCHITECTURE_AND_OPERATIONS.md) e [governança de recursos](../SHARED_MEMORY_GOVERNANCE.md) |
| Engenharia, upstream e releases | [GitOps](../GITOPS_GOVERNANCE.md), [engenharia de release](../LIA_F3_1_RELEASE_ENGINEERING.md) e [changelog](../../CHANGELOG.md) |
| Runbooks e recuperação | [Arquitetura, operação e runbook](../ARCHITECTURE_AND_OPERATIONS.md) |
| Auditoria e validação | [Rastreabilidade de releases](../GITOPS_GOVERNANCE.md) |
| ADR, registro de riscos e contratos | Nenhum aceite novo é inferido. Registrar lacuna com impacto, dono a confirmar, decisão e prova necessária; não criar contrato vazio para preencher a árvore. |

## Matriz mínima para handoff

| Controle | Prova exigida |
| --- | --- |
| Origem | URL do repositório, ref, SHA aprovado e licença upstream se aplicável. |
| Release | SHA/digest do artefato e resultado de CI; não confundir branch integrada com release aprovada. |
| Execução | Ambiente, versão realmente servida, data UTC, responsável autorizado e teste E2E correspondente. |
| Recuperação | Procedimento, artefato verificável, checksum e restauração ensaiada separadamente. |
| Continuidade | Estado, dependências, risco, próximo aceite, dono confirmado ou a definir. |

Use identificadores e links auditáveis. Registre `PASS` apenas para o escopo executado, `PARCIAL` para cobertura incompleta, `BLOQUEADO` com motivo ou `NÃO VERIFICADO` quando não houver coleta. Git não recebe credenciais, pesos nem dados operacionais sensíveis. Gere SHA256SUMS para pacotes fechados; não use um manifesto estático da árvore viva como prova de release.

## Reconciliação de decisões e evidências

| Decisão revisada | Evidência no Git | Próxima validação |
| --- | --- | --- |
| Reter separação entre fonte, distribuição e execução | [GitOps](../GITOPS_GOVERNANCE.md) documenta upstream, tag e checksums; [PR #7](https://github.com/anselmo1983/Lia-Local/pull/7) alterou arquitetura e governança. | Verificar versão e digest da instalação efetivamente ativa antes de tratar a referência histórica como estado atual. |
| Compartilhar GPU/RAM sem encerrar o trabalho alheio | [Governança de recursos](../SHARED_MEMORY_GOVERNANCE.md) define lock, contenção e teste físico. [Código de recursos](../../src/resources/mod.rs) distingue disponibilidade e memória reclamada. | Provar RAM/VRAM efetivamente devolvidas antes de concluir o aceite; eventual adaptador legado não comprova a autoridade ativa. |
| Preservar o fork após unificação da interface | [Contrato Web UI](../LIA_WEB_UI_LIFECYCLE.md) e [Engenharia de Release](../LIA_F3_1_RELEASE_ENGINEERING.md) são fontes deste fork, não documentação da PWA unificada. | Não duplicar deploy nem reativar serviços históricos por conta da revisão de documentação. |
