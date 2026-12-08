# Исключающее ИЛИ

Выход true, если входы различаются.

| a | b | out |
| --- | --- | --- |
| false | false | false |
| false | true | true |
| true | false | true |
| true | true | false |

Вход `a` подключают обязательно. Остальные можно оставить свободными: свободный вход читается как false и на результат не влияет.

```toml
[[block]]
id = "both"
type = "xor"
```
