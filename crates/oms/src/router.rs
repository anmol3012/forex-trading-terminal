use forexpro_lp_core::{ClOrdId, LiquidityProvider, LpError, LpOrder};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone)]
pub struct LpMetrics {
    pub lp_id: String,
    pub connected: bool,
    pub total_sent: u64,
    pub total_filled: u64,
    pub total_rejected: u64,
    pub avg_latency_ms: u64,
}

impl LpMetrics {
    pub fn fill_ratio(&self) -> f64 {
        if self.total_sent == 0 {
            1.0
        } else {
            (self.total_filled as f64) / (self.total_sent as f64)
        }
    }
}

pub struct SmartOrderRouter {
    providers: Vec<Arc<dyn LiquidityProvider>>,
    metrics: RwLock<HashMap<String, LpMetrics>>,
}

impl SmartOrderRouter {
    pub fn new(providers: Vec<Arc<dyn LiquidityProvider>>) -> Self {
        let mut map = HashMap::new();
        for p in &providers {
            map.insert(
                p.id().to_string(),
                LpMetrics {
                    lp_id: p.id().to_string(),
                    connected: false,
                    total_sent: 0,
                    total_filled: 0,
                    total_rejected: 0,
                    avg_latency_ms: 25,
                },
            );
        }
        Self {
            providers,
            metrics: RwLock::new(map),
        }
    }

    pub fn providers(&self) -> &[Arc<dyn LiquidityProvider>] {
        &self.providers
    }

    pub async fn mark_connected(&self, lp_id: &str, connected: bool) {
        if let Some(m) = self.metrics.write().await.get_mut(lp_id) {
            m.connected = connected;
        }
    }

    pub async fn record_fill(&self, lp_id: &str, latency_ms: u64) {
        if let Some(m) = self.metrics.write().await.get_mut(lp_id) {
            m.total_filled = m.total_filled.saturating_add(1);
            m.avg_latency_ms = (m.avg_latency_ms + latency_ms) / 2;
        }
    }

    pub async fn record_reject(&self, lp_id: &str) {
        if let Some(m) = self.metrics.write().await.get_mut(lp_id) {
            m.total_rejected = m.total_rejected.saturating_add(1);
        }
    }

    pub async fn snapshot_metrics(&self) -> Vec<LpMetrics> {
        let mut list: Vec<LpMetrics> = self.metrics.read().await.values().cloned().collect();
        list.sort_by(|a, b| a.lp_id.cmp(&b.lp_id));
        list
    }

    /// Selects ranked LPs (connected first, highest fill ratio, lowest latency), excluding already-rejected LPs.
    pub async fn select_lp(
        &self,
        excluded_lps: &[String],
        preferred_lp: Option<&str>,
    ) -> Option<Arc<dyn LiquidityProvider>> {
        let guard = self.metrics.read().await;
        let mut candidates: Vec<(Arc<dyn LiquidityProvider>, bool, i64, u64)> = Vec::new();

        for p in &self.providers {
            if excluded_lps.iter().any(|e| e == p.id()) {
                continue;
            }
            let m = guard.get(p.id());
            let connected = m.is_some_and(|x| x.connected);
            if !connected {
                continue;
            }
            let is_preferred = preferred_lp.is_some_and(|pref| pref == p.id());
            let fill_bps = m.map_or(10000, |x| (x.fill_ratio() * 10000.0) as i64);
            let latency = m.map_or(50, |x| x.avg_latency_ms);
            candidates.push((Arc::clone(p), is_preferred, fill_bps, latency));
        }

        candidates.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
        });

        candidates.into_iter().next().map(|c| c.0)
    }

    pub async fn send_order(&self, lp_id: &str, order: &LpOrder) -> Result<(), LpError> {
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == lp_id)
            .ok_or_else(|| LpError::Disconnected(lp_id.to_string()))?;

        if let Some(m) = self.metrics.write().await.get_mut(lp_id) {
            m.total_sent = m.total_sent.saturating_add(1);
        }
        provider.send_order(order).await
    }

    pub async fn cancel_order(&self, lp_id: &str, id: &ClOrdId) -> Result<(), LpError> {
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == lp_id)
            .ok_or_else(|| LpError::Disconnected(lp_id.to_string()))?;
        provider.cancel_order(id).await
    }

    pub async fn query_status(&self, lp_id: &str, id: &ClOrdId) -> Result<(), LpError> {
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == lp_id)
            .ok_or_else(|| LpError::Disconnected(lp_id.to_string()))?;
        provider.order_status(id).await
    }
}
