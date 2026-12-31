use std::pin::pin;
use std::time::Duration;

use anyhow::{Result, bail};
use rmcp::RoleServer;
use rmcp::model::ProgressNotificationParam;
use rmcp::service::RequestContext;
use tokio::time::{self, Instant};

use crate::ring::{Bell, WaitEnd};
use crate::screen::Detail;
use crate::watch::WatchRequest;

pub struct RingWaiter;

impl RingWaiter {
    const SHORTEST_SECONDS: f64 = 1.0;
    const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);
    const LONGEST_WAIT_WITHOUT_SIGN_OF_LIFE: Duration = Duration::from_secs(25 * 60);
    const SIGN_OF_LIFE_INTERVAL: Duration = Duration::from_secs(4 * 60);

    pub async fn wait(
        bell: &Bell,
        request: &WatchRequest,
        context: &RequestContext<RoleServer>,
    ) -> Result<WaitEnd> {
        let progress_token = context.meta.get_progress_token();
        let longest_wait = if progress_token.is_some() {
            Self::LONGEST_WAIT
        } else {
            Self::LONGEST_WAIT_WITHOUT_SIGN_OF_LIFE
        };
        let wait = request.seconds.map_or(longest_wait, |seconds| {
            Duration::from_secs_f64(
                seconds.clamp(Self::SHORTEST_SECONDS, longest_wait.as_secs_f64()),
            )
        });
        let mut next_ring = pin!(bell.next_ring(request.detail.unwrap_or(Detail::High), wait));
        let started_at = Instant::now();
        let mut signs_of_life = time::interval_at(
            started_at + Self::SIGN_OF_LIFE_INTERVAL,
            Self::SIGN_OF_LIFE_INTERVAL,
        );
        loop {
            tokio::select! {
                end = &mut next_ring => return end,
                () = context.ct.cancelled() => bail!("the client cancelled this call"),
                _ = signs_of_life.tick() => {
                    bell.listen()?;
                    if let Some(token) = progress_token.clone() {
                        let seconds = started_at.elapsed().as_secs_f64();
                        let _ = context
                            .peer
                            .notify_progress(ProgressNotificationParam::new(token, seconds))
                            .await;
                    }
                }
            }
        }
    }
}
