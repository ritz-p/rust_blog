use std::collections::HashMap;

use rocket::fairing::{Fairing, Info, Kind};
use rocket::fs::FileServer;
use rocket::http::Header;
use rocket::{Ignite, Request, Response, Rocket};
use rocket_dyn_templates::Template;
use sea_orm::DatabaseConnection;

mod get;

use get::{
    article::article_detail,
    category::{category_detail, category_list},
    error::{
        bad_gateway::bad_gateway, bad_request::bad_request, forbidden::forbidden,
        gateway_timeout::gateway_timeout, internal_server_error::internal_server_error,
        not_found::not_found, request_timeout::request_timeout,
        service_unavailable::service_unavailable, unauthorized::unauthorized,
    },
    fixed_content::fixed_content_detail,
    index::{index, index_archive, index_archive_page, search},
    static_asset::{bulma_css, nav_js, site_css},
    tag::{tag_detail, tag_list},
};

use crate::utils::config::CommonConfig;

pub struct SecurityHeaders;

#[rocket::async_trait]
impl Fairing for SecurityHeaders {
    fn info(&self) -> Info {
        Info {
            name: "Security Headers",
            kind: Kind::Response,
        }
    }

    async fn on_response<'r>(&self, _req: &'r Request<'_>, res: &mut Response<'r>) {
        if !res.headers().contains("Content-Security-Policy") {
            res.set_header(Header::new(
                "Content-Security-Policy",
                rust_blog::adsense::DEFAULT_CSP.as_str(),
            ));
        }
        res.set_header(Header::new(
            "Referrer-Policy",
            "strict-origin-when-cross-origin",
        ));
        res.set_header(Header::new("X-Content-Type-Options", "nosniff"));
        res.set_header(Header::new("X-Frame-Options", "DENY"));
        res.set_header(Header::new(
            "Permissions-Policy",
            "geolocation=(), microphone=(), camera=()",
        ));
        res.set_header(Header::new(
            "Strict-Transport-Security",
            "max-age=31536000; includeSubDomains",
        ));
    }
}

pub async fn launch(
    db: DatabaseConnection,
    config_map: HashMap<String, String>,
) -> anyhow::Result<Rocket<Ignite>> {
    let redirects = rust_blog::redirects::RedirectMap::load(&config_map)?;
    if !redirects.articles.is_empty() || !redirects.pages.is_empty() {
        redirects.validate_database(&db).await?;
    }
    let navigation = rust_blog::sections::Navigation::from_config(&config_map)?;
    navigation.validate_database(&db).await?;
    let template_navigation = navigation.clone();
    rocket::build()
        .manage(rust_blog::adsense::AdSense::from_config(&config_map)?)
        .manage(navigation)
        .manage(redirects)
        .manage(db)
        .manage(CommonConfig {
            age_notice_days: crate::utils::config::age_notice_days(&config_map)?,
            articles_per_page: crate::utils::config::articles_per_page(&config_map),
            site_name: config_map.get("site_name").cloned(),
            description: config_map.get("description").cloned(),
            timezone: crate::utils::config::timezone(&config_map)?,
            default_icatch_path: config_map.get("default_icatch_path").cloned(),
            favicon_path: config_map.get("favicon_path").cloned(),
            public_url: config_map.get("public_url").cloned(),
        })
        .attach(SecurityHeaders)
        .attach(Template::custom(move |engines| {
            rust_blog::sections::install_navigation(&mut engines.tera, &template_navigation, false)
                .expect("valid navigation template");
        }))
        .mount(
            "/",
            routes![
                get::sections::home,
                get::sections::all,
                get::sections::section,
                fixed_content_detail,
                index,
                search,
                get::sections::updated,
                index_archive,
                index_archive_page,
                article_detail,
                get::redirect::article_redirect,
                get::redirect::page_redirect,
                get::discovery::sitemap,
                get::discovery::robots,
                get::feed::feed,
                get::static_asset::ads_txt,
                get::static_asset::adsense_js,
                bulma_css,
                site_css,
                nav_js,
                tag_list,
                tag_detail,
                category_list,
                category_detail
            ],
        )
        .mount(
            "/image",
            FileServer::from(
                config_map
                    .get("image_dir")
                    .map(String::as_str)
                    .unwrap_or("content/image"),
            ),
        )
        .mount(
            "/icon",
            FileServer::from(
                config_map
                    .get("icon_dir")
                    .map(String::as_str)
                    .unwrap_or("content/icon"),
            ),
        )
        .register(
            "/",
            catchers![
                not_found,
                bad_gateway,
                bad_request,
                forbidden,
                gateway_timeout,
                internal_server_error,
                request_timeout,
                service_unavailable,
                unauthorized
            ],
        )
        .launch()
        .await
        .map_err(Into::into)
}
