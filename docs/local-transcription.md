# Local transcription providers

Vibe uses cloud speech-to-text by default. You can point voice input at a local
provider instead, without changing that default for other users.

## How it works

A local provider is a websocket endpoint that speaks Vibe's realtime
transcription protocol. Vibe streams PCM audio to it and receives transcription
text back.

```text
Microphone → Vibe → ws://127.0.0.1:8765 → your local STT server → transcript
```

The sample rate is sent in the `session.update` message, so the server can
resample audio from the microphone's native rate to whatever its model expects.

## Quick start

Run a local server that implements the protocol, then add both required entries
to `~/.vibe/config.toml`:

```toml
[[transcribe_providers]]
name = "local"
api_base = "ws://127.0.0.1:8765"

[[transcribe_models]]
name = "local-model"
provider = "local"
alias = "local"
```

The provider defines the endpoint. The model connects that endpoint to an
alias. The `/voice` menu lists models.

Enable voice mode and select the provider with `/voice`, or set it permanently:

```toml
voice_mode_enabled = true
active_transcribe_model = "local"
```

Loopback providers such as `127.0.0.1` and `localhost` do not require an API
key.

## Using existing STT tools

Popular tools such as Handy or whisper.cpp do not all speak this protocol
natively. A small local adapter can expose the protocol to Vibe while calling
your existing tool behind the scenes. The adapter can live outside the Vibe
repository; Vibe only needs the endpoint address, so you can switch tools
without changing the provider configuration.

The address can be a host and port or a full URL:

```text
127.0.0.1:8765
ws://127.0.0.1:8765
wss://stt.example.com
```

## The /voice menu

The `/voice` panel includes a Transcription provider submenu. It lets you:

- pick a provider for the current session,
- add a custom provider by name and address,
- edit an existing provider,
- delete a provider.

Provider picks apply to the current session only, so the saved default stays
cloud. The cloud default can neither be deleted nor edited.

## Defaults and sessions

Cloud remains the default transcription provider. To make a local provider the
permanent default, set `active_transcribe_model` in `config.toml`.
