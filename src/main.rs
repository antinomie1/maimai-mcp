use env_logger::Target;
use maimai_mcp::core::update;
use maimai_mcp::tools::{b50, finish, music, progress, score, user};
use rmcp::{ServiceExt, handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};

#[derive(Clone, Default)]
pub struct MaimaiMcpServer;

// A row describes the MCP method, its typed input, handler and optional response-format field.
// Generate the entire impl so tool_router still sees every ordinary #[tool] method.
macro_rules! mcp_tools {
    (@format $p:ident) => { None::<String> };
    (@format $p:ident.$field:ident) => { $p.$field.clone() };
    ($( $name:ident($params:path) => $handler:path $(, $format:ident)?; $desc:literal; )+) => {
        #[tool_router(server_handler)]
        impl MaimaiMcpServer {
            $(
                #[tool(description = $desc)]
                async fn $name(&self, Parameters(p): Parameters<$params>) -> Result<CallToolResult,String> {
                    let fmt=mcp_tools!(@format p $(.$format)?);
                    Ok(finish($handler(p).await,fmt.as_deref()))
                }
            )+
        }
    };
}

mcp_tools! {
    mai_b50(b50::B50Params) => b50::b50, output_format;
        "B50 / AP50 image (b50, ap50). Query by QQ (bound source) or DivingFish username.";
    mai_play_score(score::PlayScoreParams) => score::play_score, output_format;
        "User's records on all difficulties of one song (info / minfo)";
    mai_song_stats(score::SongStatsParams) => score::song_stats;
        "Global play statistics of a chart: play count, fitted difficulty, average achievement (ginfo)";
    mai_score_line(score::ScoreLineParams) => score::score_line;
        "Allowed TAP GREAT count for a target achievement line (分数线). Call without arguments for help.";
    mai_rise_score(score::RiseParams) => score::rise_score, output_format;
        "Chart recommendations that raise the user's DX Rating (我要上分 / 我要在13+上5分)";
    mai_chart_info(music::ChartInfoParams) => music::chart_info, output_format;
        "Chart info card of a song found by alias, id or title (XXX是什么歌 / id xxx)";
    mai_search_song(music::SearchParams) => music::search_song, output_format;
        "Search songs by title, internal constant (定数), bpm, artist (曲师) or charter (谱师) (查歌)";
    mai_alias_query(music::AliasParams) => music::alias_query;
        "All known aliases of a song (XXX有什么别名)";
    mai_random_song(music::RandomParams) => music::random_song, output_format;
        "Random song of a level, optional difficulty colour and SD/DX type (随个[dx][紫]13+)";
    mai_what(music::WhatParams) => music::mai_what, output_format;
        "What to play today (mai什么); rise=true picks a chart that can raise rating (今日mai打什么上分)";
    mai_fortune(music::FortuneParams) => music::fortune, output_format;
        "Today's maimai fortune: luck value, do/don't list and a recommended song (今日运势)";
    mai_rating_table(progress::RatingTableParams) => progress::rating_table;
        "Level constant table image for lv7-15 without user data (13+定数表)";
    mai_level_table(progress::LevelTableParams) => progress::level_table, output_format;
        "User's completion table of a level, ranks or fc/ap/fs/fdx goal (13+完成表 / 14ap完成表)";
    mai_level_progress(progress::LevelProgressParams) => progress::level_progress, output_format;
        "Progress of a level towards a goal with completed / unfinished / unplayed lists (14 sss 进度 / 14ap未完成进度)";
    mai_level_score_list(progress::ScoreListParams) => progress::level_score_list, output_format;
        "User's scores of a level or constant sorted by achievement (13+分数列表 / 13.7分数列表)";
    mai_plate_table(progress::PlateParams) => progress::plate_table, output_format;
        "Plate completion table (祝极完成表 / 霸者完成表 2); without version returns plate requirements (牌子条件)";
    mai_plate_progress(progress::PlateParams) => progress::plate_progress, output_format;
        "Unfinished charts of a plate per difficulty (舞将进度 / 彩神进度)";
    mai_bind_divingfish(user::BindDfParams) => user::bind_divingfish;
        "DivingFish OAuth binding (绑定水鱼): call without code for the link, then with the confirmation code";
    mai_bind_lxns(user::BindLxParams) => user::bind_lxns;
        "LXNS OAuth binding (lxbind): call without code for the link, then with the authorization code";
    mai_user_settings(user::SettingsParams) => user::user_settings;
        "View settings, switch score source (数据源) or theme (主题)";
    mai_rating_ranking(b50::RankingParams) => b50::rating_ranking, output_format;
        "DivingFish prober rating ranking, find a username, or the QQ user's own rank (查看排名 / 我的排名)";
    mai_group_rank(b50::GroupRankParams) => b50::group_rank;
        "Leaderboard of group members by DX Rating";
    mai_update_data(user::UpdateParams) => user::update_data;
        "Refresh song / alias / plate data online and re-render tables (更新maimai数据 / 更新别名库 / 更新定数表)";
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).target(Target::Stderr).init();
    log::info!("Starting maimai-mcp server");
    update::spawn_scheduler();
    let service = MaimaiMcpServer.serve((tokio::io::stdin(), tokio::io::stdout())).await?;
    service.waiting().await?;
    Ok(())
}
