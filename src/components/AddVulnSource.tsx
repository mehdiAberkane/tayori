import { useState, type FormEvent } from "react";
import { ECOSYSTEMS, type VulnProvider } from "../services/vulns";

type Kind = VulnProvider["kind"];

const CHOICES: { kind: Kind; label: string; help: string }[] = [
  {
    kind: "kev",
    label: "CISA KEV : failles exploitées",
    help: "Les failles dont l'exploitation est constatée, à partir des 90 derniers jours. La CISA n'indique pas leur sévérité.",
  },
  {
    kind: "github",
    label: "Avis de sécurité GitHub",
    help: "Les avis vérifiés par GitHub pour un langage, avec sévérité, score CVSS et EPSS.",
  },
  {
    kind: "nvd",
    label: "NVD, par mot-clé",
    help: "Les CVE des 14 derniers jours qui contiennent tous ces mots. Au plus 500 : un mot trop courant est refusé à l'actualisation.",
  },
  {
    kind: "certfrAvis",
    label: "CERT-FR : avis",
    help: "Les avis de l'ANSSI, en français. Le flux ne donne pas la sévérité.",
  },
  {
    kind: "certfrAlertes",
    label: "CERT-FR : alertes",
    help: "Les alertes de l'ANSSI, plus rares et plus graves que les avis. Le flux ne donne pas la sévérité.",
  },
];

interface Props {
  busy: boolean;
  onAdd: (provider: VulnProvider) => void;
  inputClass: string;
  buttonClass: string;
}

/** Formulaire d'ajout d'une base de vulnérabilités. */
export function AddVulnSource({ busy, onAdd, inputClass, buttonClass }: Props) {
  const [kind, setKind] = useState<Kind>("kev");
  const [ecosystem, setEcosystem] = useState<string>(ECOSYSTEMS[0].id);
  const [keyword, setKeyword] = useState("");

  function submit(event: FormEvent) {
    event.preventDefault();
    if (kind === "github") onAdd({ kind, ecosystem });
    else if (kind === "nvd") onAdd({ kind, keyword });
    else onAdd({ kind });
  }

  return (
    <form onSubmit={submit} className="space-y-2">
      <label className="block text-sm">
        Base à suivre
        <select
          value={kind}
          onChange={(e) => setKind(e.target.value as Kind)}
          className={`mt-1 block w-full ${inputClass}`}
        >
          {CHOICES.map((c) => (
            <option key={c.kind} value={c.kind}>
              {c.label}
            </option>
          ))}
        </select>
      </label>
      {kind === "github" && (
        <label className="block text-sm">
          Langage ou gestionnaire de paquets
          <select
            value={ecosystem}
            onChange={(e) => setEcosystem(e.target.value)}
            className={`mt-1 block w-full ${inputClass}`}
          >
            {ECOSYSTEMS.map((e) => (
              <option key={e.id} value={e.id}>
                {e.label}
              </option>
            ))}
          </select>
        </label>
      )}
      {kind === "nvd" && (
        <label className="block text-sm">
          Mot-clé
          <input
            type="text"
            autoComplete="off"
            spellCheck={false}
            maxLength={60}
            placeholder="docker"
            value={keyword}
            onChange={(e) => setKeyword(e.target.value)}
            className={`mt-1 block w-full ${inputClass}`}
          />
        </label>
      )}
      <p className="text-xs text-zinc-500">{CHOICES.find((c) => c.kind === kind)?.help}</p>
      <p className="text-xs text-zinc-500">
        Les articles de toutes vos sources qui citent une faille exploitée portent la pastille
        « Exploitée ».
      </p>
      <button
        type="submit"
        disabled={busy || (kind === "nvd" && !keyword.trim())}
        className={buttonClass}
      >
        {busy ? "Ajout…" : "Suivre"}
      </button>
    </form>
  );
}
