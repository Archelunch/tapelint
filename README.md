# tapelint

Check field order and constraints in structured output schemas without executing Python or JavaScript. Run a probe separately to inspect responses from an OpenAI-compatible endpoint.

```sh
cargo build --release --locked
target/release/tapelint check --strict schemas/
target/release/tapelint probe --help
target/release/tapelint budget --max-tokens 2048 --reserve 256
```

See the [rule reference](skills/tapelint/RULES.md) and [configuration example](tapelint.example.toml).

## License

[MIT](LICENSE)
