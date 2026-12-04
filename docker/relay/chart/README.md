# sluice-relay Helm chart

Runs the relay image on Kubernetes: the guard checks `relay.toml`, then starts `sluice-relay` with
the relay at `/relay`, the meeting place at `/meet`, and address discovery on UDP 7842.

```sh
kubectl create secret tls relay-tls --cert=relay.crt --key=relay.key
helm install relay docker/relay/chart --set tls.secretName=relay-tls
```

- `mode: closed` (the default) lets only the endpoint ids in `access.allowlist` relay. Add the ids
  `sluice id` prints to `config`, then `helm upgrade`; the pod restarts when the config changes.
- `mode: open` lets anyone relay at the per-client rate the config sets. The guard refuses an open
  config without one.
- `behindProxy: true` is for a proxy in front that ends TLS, with no `[tls]` in the config.
- Set `relay_urls` in `config` to the URL clients dial, so the relay offers protocol v3.

One replica per release: clients are given one address, and the meeting place keeps its plates in
memory. The service keeps the client's address (`externalTrafficPolicy: Local`), which the meeting
place's per-IP rate reads. The [relay README](../README.md) has the config's rules.
