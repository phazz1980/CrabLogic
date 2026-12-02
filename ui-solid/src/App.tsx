import LogicCanvas from "./logic/LogicCanvas";

export default function App() {
  return (
    <div class="h-screen flex flex-col bg-background text-foreground">
      <header class="px-3 py-1.5 text-xs font-medium border-b border-border">CrabLogic — прототип на Solid</header>
      <div class="flex-1 min-h-0">
        <LogicCanvas />
      </div>
    </div>
  );
}
