# ИЛИ

Выход true, если хотя бы один вход true.

| a | b | out |
| --- | --- | --- |
| false | false | false |
| false | true | true |
| true | false | true |
| true | true | true |

Вход `a` подключают обязательно. Остальные можно оставить свободными: свободный вход читается как false и на результат не влияет.

```toml
[[block]]
id = "both"
type = "or"
```
