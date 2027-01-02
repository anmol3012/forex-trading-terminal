import { memo, useMemo, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { useTerminalStore } from "../store/useTerminalStore";
import { PipPrice } from "./PipPrice";

type SortCol = "symbol" | "spread";

const MarketWatchRow = memo(function MarketWatchRow({ sym }: { sym: string }) {
  const { q, prev, inst, isFav, isSelected, setSelectedSymbol, toggleFavourite } =
    useTerminalStore(
      useShallow((s) => ({
        q: s.quotes[sym],
        prev: s.prevBid[sym],
        inst: s.instruments[sym],
        isFav: s.favourites.includes(sym),
        isSelected: s.selectedSymbol === sym,
        setSelectedSymbol: s.setSelectedSymbol,
        toggleFavourite: s.toggleFavourite,
      }))
    );

  const up = q && prev ? Number(q.bid) > Number(prev) : false;
  const down = q && prev ? Number(q.bid) < Number(prev) : false;
  const isStale = !q || q.stale;
  const digits = inst?.digits ?? 5;

  let rangePct = 50;
  if (q) {
    const lo = Number(q.low_24h);
    const hi = Number(q.high_24h);
    const bid = Number(q.bid);
    if (Number.isFinite(lo) && Number.isFinite(hi) && hi > lo) {
      rangePct = Math.max(0, Math.min(100, ((bid - lo) / (hi - lo)) * 100));
    }
  }

  return (
    <tr
      className={isSelected ? "selected-row" : ""}
      onClick={() => setSelectedSymbol(sym)}
    >
      <td>
        <div className="row-gap">
          <button
            type="button"
            className={`fav-btn ${isFav ? "starred" : ""}`}
            onClick={(e) => {
              e.stopPropagation();
              toggleFavourite(sym);
            }}
            title="Toggle favourite"
          >
            ★
          </button>
          <span className="sym-name">{sym}</span>
          {!inst?.trading_enabled && <span className="badge-warn">OFF</span>}
          {isStale && (
            <span className="badge-stale" title="Stale price > 2s">
              STALE
            </span>
          )}
        </div>
        {q && (
          <div className="range-wrap" title={`24h Range: ${q.low_24h} – ${q.high_24h}`}>
            <div className="range-bar">
              <span
                className="range-dot"
                style={{ left: `${rangePct.toFixed(1)}%` }}
              />
            </div>
            <div className="hl-sub">
              {q.low_24h} – {q.high_24h}
            </div>
          </div>
        )}
      </td>
      <td className={`num price ${up ? "up" : down ? "down" : ""}`}>
        <PipPrice value={q?.bid} digits={digits} />
      </td>
      <td className={`num price ${up ? "up" : down ? "down" : ""}`}>
        <PipPrice value={q?.ask} digits={digits} />
      </td>
      <td className="num muted">{q ? q.spread_points : "—"}</td>
    </tr>
  );
});

const EMPTY_QUOTES: Record<string, never> = {};

export function MarketWatch() {
  const [onlyFavs, setOnlyFavs] = useState(false);
  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<SortCol>("symbol");
  const [sortAsc, setSortAsc] = useState(true);

  const { instruments, quotes, favourites } = useTerminalStore(
    useShallow((s) => ({
      instruments: s.instruments,
      quotes: sortBy === "spread" ? s.quotes : EMPTY_QUOTES,
      favourites: s.favourites,
    }))
  );

  const symbols = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = Object.keys(instruments).filter((sym) => {
      if (onlyFavs && !favourites.includes(sym)) return false;
      if (q && !sym.toLowerCase().includes(q)) return false;
      return true;
    });
    list.sort((a, b) => {
      if (sortBy === "spread") {
        const sa = quotes[a]?.spread_points ?? 9999;
        const sb = quotes[b]?.spread_points ?? 9999;
        return sortAsc ? sa - sb : sb - sa;
      }
      return sortAsc ? a.localeCompare(b) : b.localeCompare(a);
    });
    return list;
  }, [instruments, favourites, search, onlyFavs, sortBy, sortAsc, quotes]);

  const toggleSort = (col: SortCol) => {
    if (sortBy === col) {
      setSortAsc((v) => !v);
    } else {
      setSortBy(col);
      setSortAsc(true);
    }
  };

  return (
    <section className="panel market-watch">
      <div className="panel-header">
        <h2>Watchlist</h2>
        <div className="row-gap">
          <button
            type="button"
            className={`chip ${onlyFavs ? "active" : ""}`}
            onClick={() => setOnlyFavs((v) => !v)}
          >
            ★ Favs
          </button>
        </div>
      </div>

      <input
        type="search"
        className="search-input"
        placeholder="Filter watchlist..."
        value={search}
        onChange={(e) => setSearch(e.target.value)}
      />

      <div className="mw-table-wrap">
        <table className="data-table">
          <thead>
            <tr>
              <th
                className="sortable-th"
                onClick={() => toggleSort("symbol")}
                title="Sort by symbol"
              >
                Symbol {sortBy === "symbol" ? (sortAsc ? "▲" : "▼") : ""}
              </th>
              <th className="num">Bid</th>
              <th className="num">Ask</th>
              <th
                className="num sortable-th"
                onClick={() => toggleSort("spread")}
                title="Sort by spread"
              >
                Sprd {sortBy === "spread" ? (sortAsc ? "▲" : "▼") : ""}
              </th>
            </tr>
          </thead>
          <tbody>
            {symbols.length === 0 ? (
              <tr>
                <td colSpan={4} className="muted center">
                  No matching symbols
                </td>
              </tr>
            ) : (
              symbols.map((sym) => <MarketWatchRow key={sym} sym={sym} />)
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}
