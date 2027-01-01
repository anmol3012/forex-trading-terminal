import { useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { useTerminalStore } from "../store/useTerminalStore";

export function MarketWatch() {
  const {
    instruments,
    quotes,
    prevBid,
    favourites,
    selectedSymbol,
    setSelectedSymbol,
    toggleFavourite,
  } = useTerminalStore(
    useShallow((s) => ({
      instruments: s.instruments,
      quotes: s.quotes,
      prevBid: s.prevBid,
      favourites: s.favourites,
      selectedSymbol: s.selectedSymbol,
      setSelectedSymbol: s.setSelectedSymbol,
      toggleFavourite: s.toggleFavourite,
    }))
  );
  const [onlyFavs, setOnlyFavs] = useState(false);
  const [search, setSearch] = useState("");

  const symbols = Object.keys(instruments)
    .sort()
    .filter((sym) => {
      if (onlyFavs && !favourites.includes(sym)) return false;
      if (search && !sym.toLowerCase().includes(search.toLowerCase())) {
        return false;
      }
      return true;
    });

  return (
    <section className="panel market-watch">
      <div className="panel-header">
        <h2>Market Watch</h2>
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
        placeholder="Filter symbol..."
        value={search}
        onChange={(e) => setSearch(e.target.value)}
      />

      <div className="mw-table-wrap">
        <table className="data-table">
          <thead>
            <tr>
              <th>Symbol</th>
              <th className="num">Bid</th>
              <th className="num">Ask</th>
              <th className="num">Sprd</th>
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
              symbols.map((sym) => {
              const q = quotes[sym];
              const inst = instruments[sym];
              const isFav = favourites.includes(sym);
              const isSelected = selectedSymbol === sym;
              const prev = prevBid[sym];
              const up = q && prev ? Number(q.bid) > Number(prev) : false;
              const down = q && prev ? Number(q.bid) < Number(prev) : false;
              const ageMs = q ? Date.now() - new Date(q.ts).getTime() : 0;
              const isStale = !q || q.stale || ageMs > 2500;

              return (
                <tr
                  key={sym}
                  className={isSelected ? "selected-row" : ""}
                  onClick={() => setSelectedSymbol(sym)}
                >
                  <td>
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
                    {!inst?.trading_enabled && (
                      <span className="badge-warn">OFF</span>
                    )}
                    {isStale && (
                      <span className="badge-stale" title="Stale price > 2s">
                        STALE
                      </span>
                    )}
                    {q && (
                      <div className="hl-sub">
                        H {q.high_24h} / L {q.low_24h}
                      </div>
                    )}
                  </td>
                  <td className={`num price ${up ? "up" : down ? "down" : ""}`}>
                    {q ? q.bid : "—"}
                  </td>
                  <td className={`num price ${up ? "up" : down ? "down" : ""}`}>
                    {q ? q.ask : "—"}
                  </td>
                  <td className="num muted">{q ? q.spread_points : "—"}</td>
                </tr>
              );
            })
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}
