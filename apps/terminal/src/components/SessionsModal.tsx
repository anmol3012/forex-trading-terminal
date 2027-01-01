import { useEffect } from "react";
import { useTerminalStore } from "../store/useTerminalStore";

export function SessionsModal({ onClose }: { onClose: () => void }) {
  const { sessions, fetchSessions, revokeSession } = useTerminalStore();

  useEffect(() => {
    void fetchSessions();
  }, [fetchSessions]);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="panel-header">
          <h2>Active Device Sessions</h2>
          <button type="button" className="chip" onClick={onClose}>
            Close
          </button>
        </div>
        <table className="data-table">
          <thead>
            <tr>
              <th>Device</th>
              <th>Platform</th>
              <th>Last Seen</th>
              <th>Action</th>
            </tr>
          </thead>
          <tbody>
            {sessions.map((s) => (
              <tr key={s.id}>
                <td>
                  {s.device_name} {s.current ? "(Current)" : ""}
                </td>
                <td>{s.platform}</td>
                <td className="muted">{s.last_seen_at}</td>
                <td>
                  <button
                    type="button"
                    className="btn-danger-sm"
                    onClick={() => void revokeSession(s.id)}
                  >
                    Revoke
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
