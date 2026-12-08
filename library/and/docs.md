# И

Выход true, только если оба входа true.

| a | b | out |
| --- | --- | --- |
| false | false | false |
| false | true | false |
| true | false | false |
| true | true | true |

Вход `a` подключают обязательно. Остальные можно оставить свободными: свободный вход читается как true и на результат не влияет.

```toml
[[block]]
id = "both"
type = "and"
```
