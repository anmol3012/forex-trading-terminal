import { useEffect, useMemo, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { useTerminalStore } from "../store/useTerminalStore";
import { PipPrice } from "./PipPrice";

interface SymbolSearchModalProps {
  onClose: () => void;
}

export function SymbolSearchModal({ onClose }: SymbolSearchModalProps) {
  const {
    instruments,
    quotes,
    favourites,
    selectedSymbol,
    setSelectedSymbol,
    toggleFavourite,
  } = useTerminalStore(
    useShallow((s) => ({
      instruments: s.instruments,
      quotes: s.quotes,
      favourites: s.favourites,
      selectedSymbol: s.selectedSymbol,
      setSelectedSymbol: s.setSelectedSymbol,
      toggleFavourite: s.toggleFavourite,
    }))
  );

  const [query, setQuery] = useState("");
  const [filterMode, setFilterMode] = useState<"all" | "favs" | "fx" | "metals">(
    "all"
  );
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    return Object.values(instruments)
      .sort((a, b) => a.symbol.localeCompare(b.symbol))
      .filter((inst) => {
        if (filterMode === "favs" && !favourites.includes(inst.symbol)) {
          return false;
        }
        if (filterMode === "metals" && inst.base_currency !== "XAU") {
          return false;
        }
        if (filterMode === "fx" && inst.base_currency === "XAU") {
          return false;
        }
        if (!q) return true;
        return (
          inst.symbol.toLowerCase().includes(q) ||
          inst.base_currency.toLowerCase().includes(q) ||
          inst.quote_currency.toLowerCase().includes(q)
        );
      });
  }, [instruments, favourites, query, filterMode]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query, filterMode]);

  const chooseSymbol = (symbol: string) => {
    setSelectedSymbol(symbol);
    onClose();
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal-card search-modal"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            onClose();
          } else if (e.key === "ArrowDown" && results.length > 0) {
            e.preventDefault();
            setActiveIdx((i) => (i + 1) % results.length);
          } else if (e.key === "ArrowUp" && results.length > 0) {
            e.preventDefault();
            setActiveIdx((i) => (i - 1 + results.length) % results.length);
          } else if (e.key === "Enter" && results[activeIdx]) {
            e.preventDefault();
            chooseSymbol(results[activeIdx].symbol);
          }
        }}
      >
        <div className="panel-header">
          <h2>Symbol Search</h2>
          <button type="button" className="chip" onClick={onClose}>
            Esc
          </button>
        </div>

        <input
          ref={inputRef}
          type="search"
          className="search-modal-input"
          placeholder="Search symbol or currency (e.g. EUR, JPY, XAU)..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />

        <div className="row-gap" style={{ marginBottom: 10 }}>
          {(
            [
              ["all", "All"],
              ["favs", "★ Favourites"],
              ["fx", "Forex"],
              ["metals", "Metals"],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              className={`chip ${filterMode === id ? "active" : ""}`}
              onClick={() => setFilterMode(id)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="search-results">
          {results.length === 0 ? (
            <div className="muted center" style={{ padding: 20 }}>
              No matching instruments
            </div>
          ) : (
            results.map((inst, idx) => {
              const q = quotes[inst.symbol];
              const isFav = favourites.includes(inst.symbol);
              const isSelected = inst.symbol === selectedSymbol;
              return (
                <div
                  key={inst.symbol}
                  className={`search-row ${idx === activeIdx ? "focused" : ""} ${
                    isSelected ? "selected-row" : ""
                  }`}
                  onClick={() => chooseSymbol(inst.symbol)}
                >
                  <div className="row-gap">
                    <button
                      type="button"
                      className={`fav-btn ${isFav ? "starred" : ""}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleFavourite(inst.symbol);
                      }}
                    >
                      ★
                    </button>
                    <div>
                      <strong>{inst.symbol}</strong>
                      <div className="hl-sub">
                        {inst.base_currency} / {inst.quote_currency} ·{" "}
                        {inst.base_currency === "XAU" ? "COMMODITY" : "FOREX"}
                      </div>
                    </div>
                  </div>
                  <div className="row-gap">
                    <span className="num price">
                      <PipPrice value={q?.bid} digits={inst.digits} /> /{" "}
                      <PipPrice value={q?.ask} digits={inst.digits} />
                    </span>
                    <span className="spread-pill">
                      {q ? `${q.spread_points} pts` : "—"}
                    </span>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
