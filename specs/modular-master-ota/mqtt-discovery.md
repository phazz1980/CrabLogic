# MQTT board discovery (experimental)

Editor discovery has two independent transports: local LAN and configured management MQTT broker. A board behind NAT maintains an outbound MQTT connection. No IP, port forwarding or polling for OTA requests is required.

- Use the existing management MQTT namespace, TLS and ACL; never reuse untrusted user tag topics for management. Each installation/tenant has its own discovery scope. The editor subscribes before publishing a read-only request with a cryptographically random challenge. Boards answer once, with bounded randomized response delay. QoS 1, no retained request or response.
- A response includes board ID, display name, MCU model, core version/build ID, capabilities, protocol version and the challenge. Sign the canonical bounded response with the enrolled device P-256 key; only an independently provisioned pin grants verified status. Unknown boards may be displayed as unverified, never automatically authorized for debug/update. Don't expose credentials, IP or schema.
- The editor deduplicates by verified identity and enforces bounded response count, payload sizes, discovery window and replay protection; wrong nonce, malformed payload, duplicates and invalid signatures are rejected. A verified response is valid only for the current search. A broker disconnect clears online status.
- UX: separate MQTT search in board selection, broker profile, show transport, name, chip, version and verification state; selecting a verified board binds subsequent commands to ID, not IP. Behind NAT use MQTT for explicit on-demand commands; retain the local direct transport. Discovery alone does not grant writes.
- Tests: isolated TLS/ACL broker, two known boards and an unknown board, duplicate/replayed/out-of-order responses, wrong scope/nonce/signature, bounded timeout, reconnect and real hardware behind NAT. Verify no impact on the ordinary logic cycle; discovery processing belongs in the worker.

Implemented in the shared wire protocol, mTLS host, experimental stage-2 management MQTT worker, and read-only editor search. The production 4 MiB kernel does not yet include MQTT management, and selecting a board for upload/debug is not implemented. Unknown devices are advisory only, never selectable for operations. The 4 MiB transient Recovery workflow remains independently blocked until the physical OTA regression is validated.

Provision the experimental device with `mqtt_discovery_scope` (an ASCII identifier chosen by the installation) and optional `mqtt_discovery_name`. The broker allows that device to subscribe only to `crablogic/v1/discovery/<scope>/request` and publish only to `.../response/<board_id>`; the authorized editor can publish the request and subscribe to `.../response/+`. No retain or QoS0. Discovery is disabled when the scope is missing. Actor-specific broker ACLs are required; do not expose this namespace to project MQTT topics.

The native editor reads a local JSON profile whose location is in `CRAB_MQTT_DISCOVERY_CONFIG`. Paths to certificates and private keys are resolved relative to that profile; the browser frontend receives only board metadata. Example (replace with actual enrolled TLS material and 130-hex-character uncompressed P-256 public keys):
```json
{
  "host": "mqtt.example.org",
  "port": 8883,
  "client_id": "editor-discovery-unique",
  "scope": "installation-1",
  "ca_pem": "ca.pem",
  "client_cert_pem": "editor.crt",
  "client_key_pem": "editor.key",
  "pins": {}
}
```
An empty pins map intentionally marks all responses unverified. Populate by an independent provisioning process, not by accepting a key advertised in discovery.

Tests: protocol rejects invalid signature, scope, nonce, malformed lengths and duplicate IDs; the loopback TLS broker test simulates three boards (two pinned, one unknown), with stale signed responses and duplicate replies. Hardware, firmware integration and upload via MQTT are not validated by these host tests.
