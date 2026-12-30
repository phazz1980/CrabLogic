# Initial physical USB enrollment
The two public pinned binary inputs come from the already measured ESP-IDF 5.3.3 C6 rollback build. They contain no board identity or credentials.
- bootloader: 22368 bytes, SHA-256 2666F6445DA681C5FF8161E155FA6513157E1F17062EEB90BD29ED82848700D0
- table: 3072 bytes, SHA-256 4E8B0392660DE795ECBD6ADD2BDCB8A071319D60B19D308E7D7B50FEF229BF7C
The application enforces both pins and the exact geometry. The compact Recovery build keeps mutual TLS with P-256 certificates and hostname validation.
The installer first writes/reads back the migrated main and module layout through the explicitly selected physical C6 USB ROM session. Only then it creates a domain-separated USB initial storage receipt (not a fictitious completed OTA transfer), initializes the journal/anchor and new per-board keys. It reads back the full flash again, reboots, verifies signed device inventory on the pinned mTLS connection, and then publishes the private local profile. Failure triggers restoration using the verified original flash and exact MAC.
Profiles are local to the editor, never in the release ZIP or the project. Network logic upload/update/debug automatically selects the profile by exact endpoint and verifies device identity cryptographically. Legacy plain TCP never authorizes kernel writes.
