import ReactMarkdown, { type Components } from "react-markdown";
import { useMemo } from "react";
import remarkGfm from "remark-gfm";

/** Styles of the help text: headings, lists, tables and code in the theme colours. */
function makeComponents(onLink?: (href: string) => void): Components {
  return {
    h1: ({ children }) => <h3 className="mt-1 mb-2 text-base font-semibold">{children}</h3>,
    h2: ({ children }) => <h4 className="mt-3 mb-1.5 text-sm font-semibold">{children}</h4>,
    h3: ({ children }) => <h5 className="mt-3 mb-1 text-sm font-medium">{children}</h5>,
    p: ({ children }) => <p className="mb-2 leading-relaxed">{children}</p>,
    ul: ({ children }) => <ul className="mb-2 list-disc space-y-0.5 pl-5">{children}</ul>,
    ol: ({ children }) => <ol className="mb-2 list-decimal space-y-0.5 pl-5">{children}</ol>,
    code: ({ children }) => (
      <code className="rounded bg-muted px-1 py-0.5 font-mono text-[0.85em]">{children}</code>
    ),
    pre: ({ children }) => (
      <pre className="mb-2 overflow-x-auto rounded-md bg-muted p-2 text-xs [&_code]:bg-transparent [&_code]:p-0">
        {children}
      </pre>
    ),
    table: ({ children }) => (
      <div className="mb-2 overflow-x-auto">
        <table className="w-full border-collapse text-xs">{children}</table>
      </div>
    ),
    th: ({ children }) => (
      <th className="border border-border px-2 py-1 text-left font-medium">{children}</th>
    ),
    td: ({ children }) => <td className="border border-border px-2 py-1 align-top">{children}</td>,
    // Web links open in the system browser, as the other links of the app; other links go to onLink
    // (a page of the help) or stay plain text. Pictures of the block folder come later.
    a: ({ href, children }) => {
      if (href && /^https?:/.test(href)) {
        return (
          <a href={href} target="_blank" rel="noreferrer" className="underline">
            {children}
          </a>
        );
      }
      if (href && onLink) {
        return (
          <a
            href={href}
            className="underline"
            onClick={(e) => {
              e.preventDefault();
              onLink(href);
            }}
          >
            {children}
          </a>
        );
      }
      return <span className="underline">{children}</span>;
    },
    img: ({ alt }) => (alt ? <span className="italic text-muted-foreground">[{alt}]</span> : null),
  };
}

/** Markdown of the help, rendered without raw HTML. `onLink` gets the target of an inner link. */
export function Markdown({ text, onLink }: { text: string; onLink?: (href: string) => void }) {
  const components = useMemo(() => makeComponents(onLink), [onLink]);
  return (
    <div className="text-sm text-foreground">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
}
