# LIA Local AI (Fork of `sigoden/aichat`)

> **Canonical Branch:** `main` | **Upstream Base:** [`sigoden/aichat`](https://github.com/sigoden/aichat) `v0.30.0` (`82976d3`) | **Production UI:** `https://lia-local.home/playground`

**LIA Local AI** is the local-first, privacy-preserving AI runtime, Web UI, CLI, and REPL built on `aichat`, integrating cleanly with the LIA OS federated ecosystem via explicit HTTP/JSON-RPC contracts (without duplicating external services).

## LIA Local AI Capabilities
- **100% Offline Web UI (Playground & Arena):** Zero-CDN LIA Obsidian design system ([`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md)), progressive disclosure, human-in-the-loop approval modals, and WCAG-hardened controls.
- **GPU & RAM Resource Control (`src/resources/mod.rs`):** Release GPU & RAM, Studio Mode admission blocking, Resume AI, live telemetry, idle-unload policy, and zero involuntary model autoload.
- **Cognitive Federation (`src/federation/mod.rs`):** Governed integration with CT112 SystemOne, CT113 Memory/Knowledge, CT114 Research, CT201 Hermes Agent, CT202 Knowledge Vault, and CT220 MCP Hub, with offline spooling and secret redaction.
- **Federated Knowledge Lifecycle (`src/knowledge/mod.rs`):** Retrieval-first querying, SystemOne curation (`KEEP`/`WATCH`/`KILL`), Vault SHA-256 verification, revalidation, and governed dry-run cleanup.
- **Performance Governance F10.3 (`src/perf/mod.rs`, `scripts/s04-perf-gate.sh`):** Fast Path isolation, circuit breaker, bounded concurrency, TTL caching, and zero aggressive polling.
- **Native Distribution & Lifecycle (`scripts/lia-local-ai`, `scripts/build-release.sh`, `scripts/install-lia-local-ai.sh`):** Atomic user-space installation (`~/.local/bin/lia-local-ai-core`), zero silent fallback to `/usr/bin/aichat`, and SHA-256 verified rollback.

## Documentation Index
- **Shared RAM and VRAM (Lia Local / Lia Studio):** [`docs/SHARED_MEMORY_GOVERNANCE.md`](docs/SHARED_MEMORY_GOVERNANCE.md)
- **Architecture, Capabilities, Security, Performance & Runbook:** [`docs/ARCHITECTURE_AND_OPERATIONS.md`](docs/ARCHITECTURE_AND_OPERATIONS.md)
- **GitOps, Branch Strategy, Release Process & S06 Traceability:** [`docs/GITOPS_GOVERNANCE.md`](docs/GITOPS_GOVERNANCE.md)
- **Design System (LIA Obsidian):** [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md)
- **Web UI Lifecycle Contract:** [`docs/LIA_WEB_UI_LIFECYCLE.md`](docs/LIA_WEB_UI_LIFECYCLE.md)
- **Native Distribution & Release Engineering:** [`docs/LIA_F3_1_RELEASE_ENGINEERING.md`](docs/LIA_F3_1_RELEASE_ENGINEERING.md)
- **Changelog:** [`CHANGELOG.md`](CHANGELOG.md)

---

## Restauracao plug-and-play (clone limpo, sem baixar modelos)

### Pre-requisitos

**Caminho recomendado — bundle versionado em `dist/` (sem compilar):**
Linux x86_64, `bash`, `curl`, `tar` e `sha256sum`; `systemd --user` apenas
se for usar o servico opcional. Nao exige toolchain Rust nem download de
modelos: a config deve apontar para um endpoint/modelo ja existente.
Bundle mais recente: `dist/lia-local-ai-0.30.0-lia.a25caad-linux-x86_64.tar.gz`
(commit `a25caad`, SHA-256
`bbafc4799a83dd46f929beeec7cf70b243c0c3be506f784a1873d53093d30422`,
conferivel no `.sha256` ao lado e no `SHA256SUMS` interno do bundle).

**Alternativa — compilar do fonte (`scripts/build-release.sh`):**
toolchain Rust stable via rustup, com `~/.cargo/bin` no `PATH`
(`export PATH="$HOME/.cargo/bin:$PATH"`; provado com cargo/rustc 1.100.1
em 2026-12-12), linker C (`cc`/`gcc`) e `pkg-config`. O
`cargo build --release --locked` precisa do cache de crates
(`~/.cargo/registry`): na primeira compilacao ele baixa as dependencias
do crates.io — sem rede e sem cache pre-populado (ou vendor), o build
falha; nesse caso use o bundle versionado. Reserve espaco em disco para
`target/` e para o cache de crates.

**Verificacao:** `scripts/verify.sh` so sai com codigo 0 se launcher e
core estiverem executaveis **e** o servidor responder em
`127.0.0.1:${LIA_VERIFY_PORT:-18080}`; servidor fora = `FAIL` + exit 1.
`scripts/verify.sh --no-server` e o opt-out explicito para checar so a
instalacao offline.

```bash
git clone https://github.com/anselmo1983/Lia-Local.git && cd Lia-Local
# 1) Instalar a partir do bundle versionado mais recente (atomico, com backup/rollback)
scripts/install-lia-local-ai.sh --dry-run --bundle "$(ls -t dist/*.tar.gz | head -1)"
scripts/install-lia-local-ai.sh --install --bundle "$(ls -t dist/*.tar.gz | head -1)"
#    Alternativa: compilar do fonte com scripts/build-release.sh e instalar o bundle gerado.
# 2) Config local (aponte para um endpoint/modelo ja existente; nenhum download)
mkdir -p ~/.config/lia-local-ai/aichat
cp -n config.local.example.yaml ~/.config/lia-local-ai/aichat/config.yaml
# 3) Servico de usuario (opcional)
install -Dm644 deploy/systemd/lia-local-ai.service ~/.config/systemd/user/lia-local-ai.service
systemctl --user daemon-reload && systemctl --user enable --now lia-local-ai
# 4) Verificar (somente leitura, nao carrega modelo)
scripts/verify.sh
```

Rollback: `scripts/install-lia-local-ai.sh --rollback`. Segredos e estado
(sessões, chaves) vivem fora do Git, em `~/.config/lia-local-ai/`.

---

## Upstream Reference — AIChat: All-in-one LLM CLI Tool

[![CI](https://github.com/sigoden/aichat/actions/workflows/ci.yaml/badge.svg)](https://github.com/sigoden/aichat/actions/workflows/ci.yaml)
[![Crates](https://img.shields.io/crates/v/aichat.svg)](https://crates.io/crates/aichat)
[![Discord](https://img.shields.io/discord/1226737085453701222?label=Discord)](https://discord.gg/mr3ZZUB9hG)

AIChat is an all-in-one LLM CLI tool featuring Shell Assistant, CMD & REPL Mode, RAG, AI Tools & Agents, and More. 

## Install

### Package Managers

- **Rust Developers:** `cargo install aichat`
- **Homebrew/Linuxbrew Users:** `brew install aichat`
- **Pacman Users**: `pacman -S aichat`
- **Windows Scoop Users:** `scoop install aichat`
- **Android Termux Users:** `pkg install aichat`

### Pre-built Binaries

Download pre-built binaries for macOS, Linux, and Windows from [GitHub Releases](https://github.com/sigoden/aichat/releases), extract them, and add the `aichat` binary to your `$PATH`.

## Features

### Multi-Providers

Integrate seamlessly with over 20 leading LLM providers through a unified interface. Supported providers include OpenAI, Claude, Gemini (Google AI Studio), Ollama, Groq, Azure-OpenAI, VertexAI, Bedrock, Github Models, Mistral, Deepseek, AI21, XAI Grok, Cohere, Perplexity, Cloudflare, OpenRouter, Ernie, Qianwen, Moonshot, ZhipuAI, MiniMax, Deepinfra, VoyageAI, any OpenAI-Compatible API provider.

### CMD Mode

Explore powerful command-line functionalities with AIChat's CMD mode.

![aichat-cmd](https://github.com/user-attachments/assets/6c58c549-1564-43cf-b772-e1c9fe91d19c)

### REPL Mode

Experience an interactive Chat-REPL with features like tab autocompletion, multi-line input support, history search, configurable keybindings, and custom REPL prompts.

![aichat-repl](https://github.com/user-attachments/assets/218fab08-cdae-4c3b-bcf8-39b6651f1362)

### Shell Assistant

Elevate your command-line efficiency. Describe your tasks in natural language, and let AIChat transform them into precise shell commands. AIChat intelligently adjusts to your OS and shell environment.

![aichat-execute](https://github.com/user-attachments/assets/0c77e901-0da2-4151-aefc-a2af96bbb004)

### Multi-Form Input

Accept diverse input forms such as stdin, local files and directories, and remote URLs, allowing flexibility in data handling.

| Input             | CMD                                  | REPL                             |
| ----------------- | ------------------------------------ | -------------------------------- |
| CMD               | `aichat hello`                       |                                  |
| STDIN             | `cat data.txt \| aichat`             |                                  |
| Last Reply        |                                      | `.file %%`                       |
| Local files       | `aichat -f image.png -f data.txt`    | `.file image.png data.txt`       |
| Local directories | `aichat -f dir/`                     | `.file dir/`                     |
| Remote URLs       | `aichat -f https://example.com`      | `.file https://example.com`      |
| External commands | ```aichat -f '`git diff`'```         | ```.file `git diff` ```          |
| Combine Inputs    | `aichat -f dir/ -f data.txt explain` | `.file dir/ data.txt -- explain` |

### Role

Customize roles to tailor LLM behavior, enhancing interaction efficiency and boosting productivity.

![aichat-role](https://github.com/user-attachments/assets/023df6d2-409c-40bd-ac93-4174fd72f030)

> The role consists of a prompt and model configuration.

### Session

Maintain context-aware conversations through sessions, ensuring continuity in interactions.

![aichat-session](https://github.com/user-attachments/assets/56583566-0f43-435f-95b3-730ae55df031)

> The left side uses a session, while the right side does not use a session.

### Macro

Streamline repetitive tasks by combining a series of REPL commands into a custom macro.

![aichat-macro](https://github.com/user-attachments/assets/23c2a08f-5bd7-4bf3-817c-c484aa74a651)

### RAG

Integrate external documents into your LLM conversations for more accurate and contextually relevant responses.

![aichat-rag](https://github.com/user-attachments/assets/359f0cb8-ee37-432f-a89f-96a2ebab01f6)

### Function Calling

Function calling supercharges LLMs by connecting them to external tools and data sources. This unlocks a world of possibilities, enabling LLMs to go beyond their core capabilities and tackle a wider range of tasks.

We have created a new repository [https://github.com/sigoden/llm-functions](https://github.com/sigoden/llm-functions) to help you make the most of this feature.

#### AI Tools & MCP

Integrate external tools to automate tasks, retrieve information, and perform actions directly within your workflow.

![aichat-tool](https://github.com/user-attachments/assets/7459a111-7258-4ef0-a2dd-624d0f1b4f92)

#### AI Agents (CLI version of OpenAI GPTs)

AI Agent = Instructions (Prompt) + Tools (Function Callings) + Documents (RAG).

![aichat-agent](https://github.com/user-attachments/assets/0b7e687d-e642-4e8a-b1c1-d2d9b2da2b6b)

### Local Server Capabilities

AIChat includes a lightweight built-in HTTP server for easy deployment.

```
$ aichat --serve
Chat Completions API: http://127.0.0.1:8000/v1/chat/completions
Embeddings API:       http://127.0.0.1:8000/v1/embeddings
Rerank API:           http://127.0.0.1:8000/v1/rerank
LLM Playground:       http://127.0.0.1:8000/playground
LLM Arena:            http://127.0.0.1:8000/arena?num=2
```

#### Proxy LLM APIs

The LLM Arena is a web-based platform where you can compare different LLMs side-by-side. 

Test with curl:

```sh
curl -X POST -H "Content-Type: application/json" -d '{
  "model":"claude:claude-3-5-sonnet-20240620",
  "messages":[{"role":"user","content":"hello"}], 
  "stream":true
}' http://127.0.0.1:8000/v1/chat/completions
```

#### LLM Playground

A web application to interact with supported LLMs directly from your browser.

![aichat-llm-playground](https://github.com/user-attachments/assets/aab1e124-1274-4452-b703-ef15cda55439)

#### LLM Arena

A web platform to compare different LLMs side-by-side.

![aichat-llm-arena](https://github.com/user-attachments/assets/edabba53-a1ef-4817-9153-38542ffbfec6)

## Custom Themes

AIChat supports custom dark and light themes, which highlight response text and code blocks.

![aichat-themes](https://github.com/sigoden/aichat/assets/4012553/29fa8b79-031e-405d-9caa-70d24fa0acf8)

## Documentation

- [Chat-REPL Guide](https://github.com/sigoden/aichat/wiki/Chat-REPL-Guide)
- [Command-Line Guide](https://github.com/sigoden/aichat/wiki/Command-Line-Guide)
- [Role Guide](https://github.com/sigoden/aichat/wiki/Role-Guide)
- [Macro Guide](https://github.com/sigoden/aichat/wiki/Macro-Guide)
- [RAG Guide](https://github.com/sigoden/aichat/wiki/RAG-Guide)
- [Environment Variables](https://github.com/sigoden/aichat/wiki/Environment-Variables)
- [Configuration Guide](https://github.com/sigoden/aichat/wiki/Configuration-Guide)
- [Custom Theme](https://github.com/sigoden/aichat/wiki/Custom-Theme)
- [Custom REPL Prompt](https://github.com/sigoden/aichat/wiki/Custom-REPL-Prompt)
- [FAQ](https://github.com/sigoden/aichat/wiki/FAQ)

## License

Copyright (c) 2023-2025 aichat-developers.

AIChat is made available under the terms of either the MIT License or the Apache License 2.0, at your option.

See the LICENSE-APACHE and LICENSE-MIT files for license details.