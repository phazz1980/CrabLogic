"""Lay out bundled examples that have no authored editor positions."""
from collections import defaultdict, deque
import json
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples"
catalog = tomllib.loads((EXAMPLES / "catalog.toml").read_text(encoding="utf-8"))
definitions = {
    file.parent.name: tomllib.loads(file.read_text(encoding="utf-8")).get("block", {})
    for file in (ROOT / "library").glob("*/block.toml")
}

def endpoint(value):
    return value.rsplit(".", 1)[0]

def coordinates(ids, links):
    """Keep connected blocks together and place signal sources left of consumers."""
    neighbors = {key: set() for key in ids}
    forward = {key: set() for key in ids}
    for source, target in links:
        if source in neighbors and target in neighbors and source != target:
            neighbors[source].add(target)
            neighbors[target].add(source)
            forward[source].add(target)
    done = set()
    y0 = 64
    for first in ids:
        if first in done:
            continue
        component = {first}
        pending = [first]
        while pending:
            for neighbor in sorted(neighbors[pending.pop()]):
                if neighbor not in component:
                    component.add(neighbor)
                    pending.append(neighbor)
        done.update(component)
        nodes = [node for node in ids if node in component]
        indegree = {node: 0 for node in nodes}
        for node in nodes:
            for target in forward[node]:
                indegree[target] += 1
        ranks = {node: 0 for node in nodes}
        queue = deque(node for node in nodes if indegree[node] == 0)
        while queue:
            node = queue.popleft()
            for target in sorted(forward[node]):
                ranks[target] = max(ranks[target], ranks[node] + 1)
                indegree[target] -= 1
                if indegree[target] == 0:
                    queue.append(target)
        lanes = defaultdict(int)
        for node in nodes:
            rank = ranks[node]
            yield node, 48 + rank * 288, y0 + lanes[rank] * 200
            lanes[rank] += 1
        y0 += max(lanes.values()) * 200 + 24

def visible(block, linked):
    kind = block["type"]
    if kind.startswith(("web_", "disp_")) or kind == "menu_item":
        return False
    info = definitions.get(kind, {})
    if info.get("hidden"):
        return info.get("pullable") and block["id"] in linked
    return True

for sample, metadata in catalog.items():
    if metadata.get("hidden"):
        continue
    path = EXAMPLES / sample / "layout.toml"
    if path.exists():
        continue
    logic = tomllib.loads((path.parent / "logic.toml").read_text(encoding="utf-8"))
    links = [(endpoint(link["from"]), endpoint(link["to"])) for link in logic.get("link", [])]
    linked = {node for link in links for node in link}
    sheets = defaultdict(list)
    for block in logic.get("block", []):
        if visible(block, linked):
            sheets[block.get("sheet", 1)].append(block["id"])
    if not sheets:
        raise ValueError(f"{sample} would have no visible logic blocks")
    lines = ["# Signal flow runs from left to right.", ""]
    for sheet, ids in sorted(sheets.items()):
        for node, x, y in coordinates(ids, links):
            lines.extend([f"[block.{json.dumps(node, ensure_ascii=False)}]", f"x = {x}.0", f"y = {y}.0"])
            if sheet != 1:
                lines.append(f"sheet = {sheet}")
            lines.append("")
    output = "\n".join(lines)
    check = tomllib.loads(output)["block"]
    points = {(pos.get("sheet", 1), pos["x"], pos["y"]) for pos in check.values()}
    assert len(points) == len(check) == sum(map(len, sheets.values()))
    path.write_text(output, encoding="utf-8", newline="\n")
    print(f"{sample}: {len(check)} blocks")