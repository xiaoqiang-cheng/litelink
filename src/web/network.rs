use super::{
    App, CancellationToken, Duration, HeaderMap, Json, State, Status, TcpListener, timeout,
};
use crate::mesh::{Listen, Plan, Report, receive, send};
use serde::Deserialize;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::io::AsyncWriteExt;

pub(super) struct Network {
    plan: Option<Plan>,
    defaults: Listen,
    phase: &'static str,
    cancel: Option<CancellationToken>,
    report: Report,
    address: Option<SocketAddr>,
    revision: u64,
    generation: u64,
    error: Option<&'static str>,
}

impl Network {
    pub fn busy(&self) -> bool {
        self.cancel.is_some()
    }
    pub fn new(plan: Option<Plan>, defaults: Listen) -> Self {
        Self {
            plan,
            defaults,
            phase: "stopped",
            cancel: None,
            report: Report::default(),
            revision: 1,
            generation: 1,
            address: None,
            error: None,
        }
    }
    fn snapshot(&self, app: &App, invite: Option<String>) -> Json<serde_json::Value> {
        Json(serde_json::json!({
            "instance":app.instance,"generation":self.generation,"revision":self.revision,
            "listen":self.plan.as_ref().map_or(self.defaults, |p|p.listen),
            "defaults":self.defaults,"managed":crate::platform::managed(),
            "configured":self.plan.is_some(),"seed":self.plan.as_ref().map(Plan::seed),
            "ip":self.plan.as_ref().and_then(|p|p.ip),"resume":self.plan.as_ref().is_some_and(|p|p.resume),
            "phase":self.phase,"report":self.report,"address":self.address,"error":self.error,
            "invite":invite,"engine":easytier::VERSION.split('-').next(),"version":env!("CARGO_PKG_VERSION")
        }))
    }
    fn start(&mut self, app: &App, plan: Plan) {
        let cancel = app.closing.child_token();
        self.cancel = Some(cancel.clone());
        self.phase = "starting";
        self.error = None;
        self.revision += 1;
        let app = app.clone();
        tokio::spawn(async move {
            let result = supervise(&app, plan, &cancel).await;
            let mut net = app.network.lock().await;
            net.report = Report::default();
            net.address = None;
            net.cancel = None;
            net.generation += 1;
            net.revision += 1;
            if let Err(reason) = result {
                net.phase = "failed";
                net.error = Some(reason);
            } else {
                net.phase = "stopped";
                net.error = None;
            }
        });
    }
}

pub(super) async fn restore(app: &App) {
    let mut net = app.network.lock().await;
    if let Some(plan) = net.plan.clone().filter(|p| p.resume) {
        net.start(app, plan);
    }
}
struct Binding(CancellationToken);
impl Drop for Binding {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn supervise(app: &App, plan: Plan, cancel: &CancellationToken) -> Result<(), &'static str> {
    let mut channel = tokio::select! {
        _=cancel.cancelled()=>return Ok(()),
        res=timeout(Duration::from_secs(120),crate::platform::launch())=>match res {
            Ok(Ok(c))=>c,
            _ if crate::platform::managed()=>return Err("无法连接组网服务，请确认其他实例已停止组网并检查服务状态。"),
            _=>return Err("未取得网卡权限。请在本机批准授权，或请管理员启用专用组网服务。"),
        }
    };
    let name = app.live.read().await.profile.name.clone();
    send(&mut channel, &(plan, name))
        .await
        .map_err(|_| "无法连接本机组网进程")?;
    let mut binding = None;
    let mut address = None;
    let mut last_ip = None;
    loop {
        let report: Report = tokio::select! {
            biased;
            _=cancel.cancelled()=>{
                drop(binding);
                let _=channel.write_u8(0).await;
                // The worker closes its end after releasing the TUN.
                let _=timeout(Duration::from_secs(6),async{while receive::<Report>(&mut channel).await.is_ok(){}}).await.map_err(|_|"未确认网卡释放，请检查系统网络状态")?;
                return Ok(());
            }
            res=timeout(Duration::from_secs(35),receive(&mut channel))=>match res{
                Ok(Ok(r))=>r,
                _=>return Err("组网进程已停止或无响应，请检查 TUN、系统授权和所选组网端口。"),
            },
        };
        let mut warning = None;
        if report.ip != last_ip {
            binding = None;
            address = None;
            last_ip = report.ip;
        }
        if let Some(ip) = report.ip.filter(|v| v.is_private())
            && address.is_none()
        {
            let addr = SocketAddr::new(ip.into(), app.listen.port());
            if app.elevated {
                warning = Some("当前以管理员运行，仅开放本机终端。请用普通用户启动 LiteLink。");
            } else if app.listen == addr
                || (app.listen.is_ipv4() && app.listen.ip().is_unspecified())
            {
                address = Some(addr);
            } else if let Ok(listener) = TcpListener::bind(addr).await {
                let guard = Binding(cancel.child_token());
                super::spawn_listener(app, listener, guard.0.clone());
                binding = Some(guard);
                address = Some(addr);
            } else {
                warning = Some("虚拟地址尚未就绪或网页端口已占用，正在重试。");
            }
        }
        let mut net = app.network.lock().await;
        if cancel.is_cancelled() {
            continue;
        }
        let phase = if report.ip.is_some() {
            "running"
        } else {
            "assigning"
        };
        if net.report != report
            || net.phase != phase
            || net.address != address
            || net.error != warning
        {
            net.revision += 1;
            net.report = report;
            net.phase = phase;
            net.address = address;
            net.error = warning;
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    instance: String,
    generation: u64,
    password: String,
    change: Change,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Create {
        seed: String,
        ip: Option<Ipv4Addr>,
        listen: Option<Listen>,
        resume: Option<bool>,
    },
    Join {
        token: String,
        seed: Option<String>,
        ip: Option<Ipv4Addr>,
        listen: Option<Listen>,
        resume: Option<bool>,
    },
    Configure {
        seed: String,
        ip: Option<Ipv4Addr>,
        listen: Option<Listen>,
        resume: Option<bool>,
    },
    Start {
        resume: Option<bool>,
    },
    Stop,
    Forget,
    Invite,
}
type Response = Result<Json<serde_json::Value>, Status>;
pub(super) async fn get(State(app): State<App>, h: HeaderMap) -> Response {
    app.session(&h)?;
    Ok(app.network.lock().await.snapshot(&app, None))
}
pub(super) async fn update(
    State(app): State<App>,
    h: HeaderMap,
    body: Result<Json<Request>, axum::extract::rejection::JsonRejection>,
) -> Response {
    app.session(&h)?;
    let Json(req) = body.map_err(|e| e.status())?;
    app.confirm(&h, req.password).await?;
    let dir = app.file.parent().unwrap();
    let mut net = app.network.lock().await;
    app.session(&h)?;
    if req.instance != app.instance || req.generation != net.generation {
        return Err(Status::CONFLICT);
    }
    let conflict = Status::CONFLICT;
    let disk = Status::INTERNAL_SERVER_ERROR;
    let mut invite = None;
    match req.change {
        Change::Invite => {
            let token = net
                .plan
                .as_ref()
                .ok_or(conflict)?
                .token()
                .map_err(|_| disk)?;
            return Ok(net.snapshot(&app, Some(token)));
        }
        Change::Stop => {
            let mut plan = net.plan.clone().ok_or(conflict)?;
            plan.resume = false;
            plan.save(dir, true).map_err(|_| disk)?;
            net.plan = Some(plan);
            if let Some(c) = &net.cancel {
                c.cancel();
                net.phase = "stopping";
            } else {
                net.phase = "stopped";
                net.error = None;
            }
        }
        _ if net.cancel.is_some() => return Err(conflict),
        Change::Forget => {
            net.plan.as_ref().ok_or(conflict)?;
            std::fs::remove_file(dir.join("network.json")).map_err(|_| disk)?;
            net.plan = None;
            net.error = None;
            net.phase = "stopped";
        }
        change => {
            let create = matches!(change, Change::Create { .. });
            let (mut plan, resume) = match change {
                Change::Start { resume } => (net.plan.clone().ok_or(conflict)?, resume),
                Change::Configure {
                    seed,
                    ip,
                    listen,
                    resume,
                } => {
                    let old = net.plan.as_ref().ok_or(conflict)?;
                    let mut plan = Plan::new(
                        Some(&old.token().map_err(|_| disk)?),
                        Some(seed),
                        ip,
                        listen.unwrap_or(old.listen),
                    )
                    .map_err(|_| Status::BAD_REQUEST)?;
                    plan.join = old.join;
                    plan.validate().map_err(|_| Status::BAD_REQUEST)?;
                    (plan, resume)
                }
                Change::Create {
                    seed,
                    ip,
                    listen,
                    resume,
                } if net.plan.is_none() => (
                    Plan::new(None, Some(seed), ip, listen.unwrap_or(net.defaults))
                        .map_err(|_| Status::BAD_REQUEST)?,
                    resume,
                ),
                Change::Join {
                    token,
                    seed,
                    ip,
                    listen,
                    resume,
                } if net.plan.is_none() => (
                    Plan::new(Some(&token), seed, ip, listen.unwrap_or(net.defaults))
                        .map_err(|_| Status::BAD_REQUEST)?,
                    resume,
                ),
                _ => return Err(conflict),
            };
            plan.resume = resume.unwrap_or(true);
            plan.save(dir, net.plan.is_some()).map_err(|_| disk)?;
            if create {
                invite = Some(plan.token().map_err(|_| disk)?);
            }
            net.plan = Some(plan.clone());
            net.start(&app, plan);
        }
    }
    net.generation += 1;
    net.revision += 1;
    Ok(net.snapshot(&app, invite))
}
