# Zigbee sensor probe (experimental)

Requires ESP32-C6 and master capability **zbsensorcfg1**. This capability identifies the experimental firmware, not validated compatibility with any hub. The stock On/Off service is still endpoint 10.

| Sensor type | Slot 1 | Slot 2 | Active input |
| --- | --- | --- | --- |
| Temperature | 11 | 12 | Temperature ×100 (centidegrees Celsius, e.g. 2345 = 23.45 °C) |
| Door/window contact | 13 | 14 | Open (true = open, false = closed) |

The pair **sensor type + slot** must be unique in the project. The master advertises only configured sensor slots. Temperature updates the local MeasuredValue attribute; periodic or change-based delivery requires the coordinator to configure reporting and binding. The actual reading and its scaling are chosen on the schema; unconfigured temperature attributes initially represent unknown. Temperature values outside −40 to +125 °C are sent as unknown. Contacts use the Zigbee IAS Zone contact-switch profile and report to the enrolled CIE. This block is not a safety or security alarm product.

The network block owns Join and Reset Zigbee. The sensor block does not reset, disconnect, or change the GPIO configuration on its own.
