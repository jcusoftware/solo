//! Blog collection planning, taxonomy pages (tags, categories, authors),
//! `Article` JSON-LD, and RSS 2.0 / Atom 1.0 feed generation (`#107`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use sws_ir::{
    BlogAuthor, BlogConfig, CollectionDef, CollectionItem, CollectionKind, CollectionRouting,
    JsonLdBlock, Node, Page, RoutePattern, SiteDocument,
};

use crate::collections::{
    PlannedCollectionPage, build_footer, build_nav_header, build_pagination_nav, detail_route,
    elem, normalize_route, paginated_route, text,
};
use crate::escape::esc_html;

/// Progressive-enhancement client script for moderated blog comments (`#113`).
pub const COMMENTS_JS: &str = include_str!("comments.js");
pub const COMMENTS_JS_SRC: &str = "/js/comments.js";
use crate::expand::expand_page_body_with_scope;

#[derive(Debug, Clone)]
struct TaxonomyRef {
    name: String,
    slug: String,
    url: String,
}

#[derive(Debug, Clone)]
struct BlogPost<'a> {
    item: &'a CollectionItem,
    url: String,
    published_at: Option<String>,
    updated_at: Option<String>,
    author: Option<TaxonomyRef>,
    categories: Vec<TaxonomyRef>,
    tags: Vec<TaxonomyRef>,
    body_text: Option<String>,
}

/// Normalize a human-readable tag, category, or author name into a URL-safe slug.
#[must_use]
pub fn taxonomy_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "item".to_string()
    } else {
        out
    }
}

fn default_prefix(list_path: &str, custom: Option<&str>, suffix: &str) -> String {
    if let Some(p) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        return normalize_route(p);
    }
    let base = normalize_route(list_path);
    if base == "/" {
        format!("/{suffix}")
    } else {
        format!("{base}/{suffix}")
    }
}

fn taxonomy_url(prefix: &str, slug: &str) -> String {
    let base = normalize_route(prefix);
    if base == "/" {
        format!("/{slug}")
    } else {
        format!("{base}/{slug}")
    }
}

fn default_feed_path(list_path: &str, custom: Option<&str>, filename: &str) -> String {
    if let Some(p) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        return p.trim_start_matches('/').to_string();
    }
    let trimmed = list_path.trim_matches('/');
    if trimmed.is_empty() {
        filename.to_string()
    } else {
        format!("{trimmed}/{filename}")
    }
}

fn field_str<'a>(item: &'a CollectionItem, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = item.fields.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn field_string_list(item: &CollectionItem, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for key in keys {
        match item.fields.get(*key) {
            Some(Value::Array(arr)) => {
                for v in arr {
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        out.push(s.to_string());
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
            Some(Value::String(s)) => {
                for part in s.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
            _ => {}
        }
    }
    out
}

fn collect_posts<'a>(
    col: &'a CollectionDef,
    routing: &CollectionRouting,
    blog_cfg: &BlogConfig,
) -> Vec<BlogPost<'a>> {
    let tag_prefix = default_prefix(&routing.list_path, blog_cfg.tag_path_prefix.as_deref(), "tag");
    let cat_prefix = default_prefix(
        &routing.list_path,
        blog_cfg.category_path_prefix.as_deref(),
        "category",
    );
    let author_prefix = default_prefix(
        &routing.list_path,
        blog_cfg.author_path_prefix.as_deref(),
        "author",
    );

    let mut posts: Vec<BlogPost<'a>> = col
        .items
        .iter()
        .filter(|it| !it.draft)
        .map(|item| {
            let url = detail_route(&routing.detail_pattern, &item.slug);
            let published_at =
                field_str(item, &["published_at", "published_on", "date"]).map(str::to_string);
            let updated_at = field_str(item, &["updated_at", "modified_at"]).map(str::to_string);
            let author = field_str(item, &["author", "author_slug"]).map(|raw| {
                let slug = taxonomy_slug(raw);
                let name = blog_cfg
                    .authors
                    .get(&slug)
                    .map_or_else(|| raw.to_string(), |a| a.name.clone());
                TaxonomyRef {
                    name,
                    url: taxonomy_url(&author_prefix, &slug),
                    slug,
                }
            });
            let categories = field_string_list(item, &["categories", "category"])
                .into_iter()
                .map(|name| {
                    let slug = taxonomy_slug(&name);
                    TaxonomyRef {
                        url: taxonomy_url(&cat_prefix, &slug),
                        slug,
                        name,
                    }
                })
                .collect();
            let tags = field_string_list(item, &["tags", "tag"])
                .into_iter()
                .map(|name| {
                    let slug = taxonomy_slug(&name);
                    TaxonomyRef {
                        url: taxonomy_url(&tag_prefix, &slug),
                        slug,
                        name,
                    }
                })
                .collect();
            let body_text = field_str(item, &["body", "content"]).map(str::to_string);
            BlogPost {
                item,
                url,
                published_at,
                updated_at,
                author,
                categories,
                tags,
                body_text,
            }
        })
        .collect();

    // Sort newest first, tie-breaking deterministically by slug.
    posts.sort_by(|a, b| {
        let a_date = a.published_at.as_deref().unwrap_or("");
        let b_date = b.published_at.as_deref().unwrap_or("");
        b_date.cmp(a_date).then_with(|| a.item.slug.cmp(&b.item.slug))
    });
    posts
}

fn post_meta_nodes(post: &BlogPost<'_>) -> Vec<Node> {
    let mut parts = Vec::new();
    if let Some(date) = &post.published_at {
        parts.push(elem(
            "time",
            BTreeMap::from([("datetime".to_string(), date.clone())]),
            Vec::new(),
            vec![text(date)],
        ));
    }
    if let Some(author) = &post.author {
        if !parts.is_empty() {
            parts.push(text(" · "));
        }
        parts.push(text("By "));
        parts.push(elem(
            "a",
            BTreeMap::from([("href".to_string(), author.url.clone())]),
            Vec::new(),
            vec![text(&author.name)],
        ));
    }
    if !post.categories.is_empty() {
        if !parts.is_empty() {
            parts.push(text(" · "));
        }
        parts.push(text("In "));
        for (i, cat) in post.categories.iter().enumerate() {
            if i > 0 {
                parts.push(text(", "));
            }
            parts.push(elem(
                "a",
                BTreeMap::from([("href".to_string(), cat.url.clone())]),
                Vec::new(),
                vec![text(&cat.name)],
            ));
        }
    }
    parts
}

fn post_card_node(post: &BlogPost<'_>) -> Node {
    let mut article_children = vec![elem(
        "h2",
        BTreeMap::new(),
        Vec::new(),
        vec![elem(
            "a",
            BTreeMap::from([("href".to_string(), post.url.clone())]),
            Vec::new(),
            vec![text(&post.item.title)],
        )],
    )];
    let meta = post_meta_nodes(post);
    if !meta.is_empty() {
        article_children.push(elem("p", BTreeMap::new(), vec!["sws-blog-meta"], meta));
    }
    if let Some(summary) = post
        .item
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(summary)]));
    }
    if !post.tags.is_empty() {
        let tag_items = post
            .tags
            .iter()
            .map(|t| {
                elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "a",
                        BTreeMap::from([("href".to_string(), t.url.clone())]),
                        Vec::new(),
                        vec![text(format!("#{}", t.name))],
                    )],
                )
            })
            .collect();
        article_children.push(elem("ul", BTreeMap::new(), vec!["sws-tag-list"], tag_items));
    }
    elem(
        "li",
        BTreeMap::new(),
        Vec::new(),
        vec![elem("article", BTreeMap::new(), Vec::new(), article_children)],
    )
}

struct BlogListContext<'a> {
    list_path: &'a str,
    rss_url: &'a str,
    atom_url: &'a str,
    page_num: usize,
    total_pages: usize,
}

fn build_blog_list_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    ctx: &BlogListContext<'_>,
    page_posts: &[BlogPost<'_>],
) -> Vec<Node> {
    let heading_text = if ctx.page_num > 1 {
        format!("{} — Page {}", col.name, ctx.page_num)
    } else {
        col.name.clone()
    };

    let mut main_children = vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text(heading_text)])];
    if let Some(desc) = col.description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        main_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(desc)]));
    }
    main_children.push(elem(
        "p",
        BTreeMap::new(),
        vec!["sws-feed-links"],
        vec![
            text("Subscribe: "),
            elem(
                "a",
                BTreeMap::from([("href".to_string(), ctx.rss_url.to_string())]),
                Vec::new(),
                vec![text("RSS feed")],
            ),
            text(" · "),
            elem(
                "a",
                BTreeMap::from([("href".to_string(), ctx.atom_url.to_string())]),
                Vec::new(),
                vec![text("Atom feed")],
            ),
        ],
    ));

    if page_posts.is_empty() {
        main_children.push(elem(
            "p",
            BTreeMap::new(),
            Vec::new(),
            vec![text("No posts published yet.")],
        ));
    } else {
        let entries = page_posts.iter().map(post_card_node).collect();
        main_children.push(elem("ul", BTreeMap::new(), vec!["sws-collection-list"], entries));
    }

    if ctx.total_pages > 1 {
        main_children.push(build_pagination_nav(
            ctx.list_path,
            ctx.page_num,
            ctx.total_pages,
        ));
    }

    vec![
        elem(
            "a",
            BTreeMap::from([("href".to_string(), "#main".to_string())]),
            vec!["skip-link"],
            vec![text("Skip to main content")],
        ),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            Vec::new(),
            main_children,
        ),
        build_footer(doc),
    ]
}

fn build_blog_detail_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    post: &BlogPost<'_>,
) -> Vec<Node> {
    let mut article_children = vec![
        elem(
            "nav",
            BTreeMap::from([("aria-label".to_string(), "Breadcrumb".to_string())]),
            vec!["sws-breadcrumb"],
            vec![elem(
                "a",
                BTreeMap::from([("href".to_string(), normalize_route(list_path))]),
                Vec::new(),
                vec![text(format!("Back to {}", col.name))],
            )],
        ),
        elem("h1", BTreeMap::new(), Vec::new(), vec![text(&post.item.title)]),
    ];
    let meta = post_meta_nodes(post);
    if !meta.is_empty() {
        article_children.push(elem("p", BTreeMap::new(), vec!["sws-blog-meta"], meta));
    }
    if let Some(summary) = post
        .item
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(summary)]));
    }
    if let Some(body) = &post.body_text {
        for para in body.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
            article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(para)]));
        }
    }
    if !post.tags.is_empty() {
        let tag_items = post
            .tags
            .iter()
            .map(|t| {
                elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "a",
                        BTreeMap::from([("href".to_string(), t.url.clone())]),
                        Vec::new(),
                        vec![text(format!("#{}", t.name))],
                    )],
                )
            })
            .collect();
        article_children.push(elem("ul", BTreeMap::new(), vec!["sws-tag-list"], tag_items));
    }

    vec![
        elem(
            "a",
            BTreeMap::from([("href".to_string(), "#main".to_string())]),
            vec!["skip-link"],
            vec![text("Skip to main content")],
        ),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            Vec::new(),
            vec![elem("article", BTreeMap::new(), Vec::new(), article_children)],
        ),
        build_footer(doc),
    ]
}

fn build_archive_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    heading: &str,
    intro: Option<&str>,
    author_profile: Option<&BlogAuthor>,
    posts: &[&BlogPost<'_>],
) -> Vec<Node> {
    let mut main_children = vec![
        elem(
            "nav",
            BTreeMap::from([("aria-label".to_string(), "Breadcrumb".to_string())]),
            vec!["sws-breadcrumb"],
            vec![elem(
                "a",
                BTreeMap::from([("href".to_string(), normalize_route(list_path))]),
                Vec::new(),
                vec![text(format!("Back to {}", col.name))],
            )],
        ),
        elem("h1", BTreeMap::new(), Vec::new(), vec![text(heading)]),
    ];
    if let Some(bio) = author_profile
        .and_then(|a| a.bio.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(intro)
    {
        main_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(bio)]));
    }
    if let Some(url) = author_profile
        .and_then(|a| a.url.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        main_children.push(elem(
            "p",
            BTreeMap::new(),
            Vec::new(),
            vec![elem(
                "a",
                BTreeMap::from([("href".to_string(), url.to_string())]),
                Vec::new(),
                vec![text("Author website")],
            )],
        ));
    }

    let entries = posts.iter().map(|p| post_card_node(p)).collect();
    main_children.push(elem("ul", BTreeMap::new(), vec!["sws-collection-list"], entries));

    vec![
        elem(
            "a",
            BTreeMap::from([("href".to_string(), "#main".to_string())]),
            vec!["skip-link"],
            vec![text("Skip to main content")],
        ),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            Vec::new(),
            main_children,
        ),
        build_footer(doc),
    ]
}

fn build_comments_section(post_slug: &str, source_route: &str) -> Node {
    let field = |children: Vec<Node>| elem("div", BTreeMap::new(), vec!["field"], children);
    let label = |for_id: &str, txt: &str| {
        elem(
            "label",
            BTreeMap::from([("for".to_string(), for_id.to_string())]),
            Vec::new(),
            vec![text(txt)],
        )
    };
    let help = |id: &str, txt: &str| {
        elem(
            "p",
            BTreeMap::from([("id".to_string(), id.to_string())]),
            vec!["field-help"],
            vec![text(txt)],
        )
    };

    let form = elem(
        "form",
        BTreeMap::from([
            ("action".to_string(), "/api/comments".to_string()),
            ("method".to_string(), "post".to_string()),
            ("data-sws-comment-form".to_string(), "true".to_string()),
        ]),
        vec!["sws-comment-form"],
        vec![
            elem(
                "input",
                BTreeMap::from([
                    ("type".to_string(), "hidden".to_string()),
                    ("name".to_string(), "post_slug".to_string()),
                    ("value".to_string(), post_slug.to_string()),
                ]),
                Vec::new(),
                Vec::new(),
            ),
            elem(
                "input",
                BTreeMap::from([
                    ("type".to_string(), "hidden".to_string()),
                    ("name".to_string(), "source_route".to_string()),
                    ("value".to_string(), source_route.to_string()),
                ]),
                Vec::new(),
                Vec::new(),
            ),
            elem(
                "div",
                BTreeMap::from([
                    ("aria-hidden".to_string(), "true".to_string()),
                    (
                        "style".to_string(),
                        "position:absolute;left:-9999px;width:1px;height:1px;overflow:hidden"
                            .to_string(),
                    ),
                ]),
                Vec::new(),
                vec![
                    label("comment-website", "Website"),
                    elem(
                        "input",
                        BTreeMap::from([
                            ("id".to_string(), "comment-website".to_string()),
                            ("type".to_string(), "text".to_string()),
                            ("name".to_string(), "website".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                            ("autocomplete".to_string(), "off".to_string()),
                        ]),
                        Vec::new(),
                        Vec::new(),
                    ),
                ],
            ),
            field(vec![
                label("comment-author", "Name"),
                elem(
                    "input",
                    BTreeMap::from([
                        ("id".to_string(), "comment-author".to_string()),
                        ("name".to_string(), "author_name".to_string()),
                        ("type".to_string(), "text".to_string()),
                        ("required".to_string(), "required".to_string()),
                        ("maxlength".to_string(), "100".to_string()),
                        ("autocomplete".to_string(), "name".to_string()),
                        (
                            "aria-describedby".to_string(),
                            "comment-author-help".to_string(),
                        ),
                    ]),
                    Vec::new(),
                    Vec::new(),
                ),
                help("comment-author-help", "Required, up to 100 characters."),
            ]),
            field(vec![
                label("comment-email", "Email (optional, never published)"),
                elem(
                    "input",
                    BTreeMap::from([
                        ("id".to_string(), "comment-email".to_string()),
                        ("name".to_string(), "author_email".to_string()),
                        ("type".to_string(), "email".to_string()),
                        ("maxlength".to_string(), "254".to_string()),
                        ("autocomplete".to_string(), "email".to_string()),
                        (
                            "aria-describedby".to_string(),
                            "comment-email-help".to_string(),
                        ),
                    ]),
                    Vec::new(),
                    Vec::new(),
                ),
                help("comment-email-help", "Optional; kept private for moderation only."),
            ]),
            field(vec![
                label("comment-body", "Comment"),
                elem(
                    "textarea",
                    BTreeMap::from([
                        ("id".to_string(), "comment-body".to_string()),
                        ("name".to_string(), "body".to_string()),
                        ("required".to_string(), "required".to_string()),
                        ("maxlength".to_string(), "2000".to_string()),
                        ("rows".to_string(), "4".to_string()),
                        (
                            "aria-describedby".to_string(),
                            "comment-body-help".to_string(),
                        ),
                    ]),
                    Vec::new(),
                    Vec::new(),
                ),
                help(
                    "comment-body-help",
                    "Comments are reviewed before appearing. Up to 2,000 characters.",
                ),
            ]),
            elem(
                "div",
                BTreeMap::from([
                    (
                        "data-sitekey".to_string(),
                        "1x00000000000000000000AA".to_string(),
                    ),
                    ("data-action".to_string(), "comment".to_string()),
                ]),
                vec!["cf-turnstile"],
                Vec::new(),
            ),
            elem(
                "noscript",
                BTreeMap::new(),
                Vec::new(),
                vec![elem(
                    "p",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![text(
                        "JavaScript is required to complete the Turnstile security check before submitting a comment.",
                    )],
                )],
            ),
            elem(
                "button",
                BTreeMap::from([("type".to_string(), "submit".to_string())]),
                Vec::new(),
                vec![text("Post comment")],
            ),
            elem(
                "p",
                BTreeMap::from([
                    ("role".to_string(), "status".to_string()),
                    ("aria-live".to_string(), "polite".to_string()),
                ]),
                vec!["form-status"],
                Vec::new(),
            ),
        ],
    );

    elem(
        "section",
        BTreeMap::from([
            ("id".to_string(), "comments".to_string()),
            ("aria-labelledby".to_string(), "comments-heading".to_string()),
        ]),
        vec!["sws-comments"],
        vec![
            elem(
                "h2",
                BTreeMap::from([("id".to_string(), "comments-heading".to_string())]),
                Vec::new(),
                vec![text("Comments")],
            ),
            elem(
                "ul",
                BTreeMap::from([
                    ("id".to_string(), "comments-list".to_string()),
                    ("data-post-slug".to_string(), post_slug.to_string()),
                ]),
                vec!["sws-comments-list"],
                Vec::new(),
            ),
            form,
        ],
    )
}

fn build_article_json_ld(doc: &SiteDocument, post: &BlogPost<'_>) -> JsonLdBlock {
    let base = doc.base_url.trim_end_matches('/');
    let abs_url = format!("{base}{}", post.url);
    let mut obj = Map::new();
    obj.insert("@context".to_string(), json!("https://schema.org"));
    obj.insert("@type".to_string(), json!("Article"));
    obj.insert("headline".to_string(), json!(post.item.title));
    if let Some(desc) = post
        .item
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        obj.insert("description".to_string(), json!(desc));
    }
    if let Some(date) = &post.published_at {
        obj.insert("datePublished".to_string(), json!(date));
    }
    if let Some(updated) = &post.updated_at {
        obj.insert("dateModified".to_string(), json!(updated));
    }
    if let Some(author) = &post.author {
        obj.insert(
            "author".to_string(),
            json!({
                "@type": "Person",
                "name": author.name,
                "url": format!("{base}{}", author.url),
            }),
        );
    }
    obj.insert(
        "publisher".to_string(),
        json!({
            "@type": "Organization",
            "name": doc.name,
            "url": doc.base_url,
        }),
    );
    obj.insert("url".to_string(), json!(abs_url));
    obj.insert("mainEntityOfPage".to_string(), json!(abs_url));
    obj.insert("inLanguage".to_string(), json!(doc.locale));
    if let Some(raw_img) = post
        .item
        .fields
        .get("cover_image")
        .or_else(|| post.item.fields.get("image"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let resolved = if let Some(media_id) = raw_img.strip_prefix("media:") {
            doc.media.get(media_id).map(|asset| {
                format!("{base}/{}", asset.src.trim().trim_start_matches('/'))
            })
        } else if raw_img.starts_with('/') {
            Some(format!("{base}{raw_img}"))
        } else if sws_ir::is_valid_https_url(raw_img) {
            Some(raw_img.to_string())
        } else {
            None
        };
        if let Some(img_url) = resolved {
            obj.insert("image".to_string(), json!(img_url));
        }
    }
    if !post.tags.is_empty() {
        let keywords: Vec<&str> = post.tags.iter().map(|t| t.name.as_str()).collect();
        obj.insert("keywords".to_string(), json!(keywords));
    }
    if let Some(cat) = post.categories.first() {
        obj.insert("articleSection".to_string(), json!(cat.name));
    }
    JsonLdBlock {
        id: Some(format!("article-{}", post.item.slug)),
        data: Value::Object(obj),
    }
}

fn parse_iso_date_parts(raw: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    let s = raw.trim();
    if s.len() < 10 {
        return None;
    }
    let y: i32 = s.get(0..4)?.parse().ok()?;
    if s.as_bytes().get(4) != Some(&b'-') || s.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    if s.len() >= 19 && matches!(s.as_bytes().get(10), Some(b'T' | b' ')) {
        let hh: u32 = s.get(11..13)?.parse().ok()?;
        let mm: u32 = s.get(14..16)?.parse().ok()?;
        let ss: u32 = s.get(17..19)?.parse().ok()?;
        if hh < 24 && mm < 60 && ss < 60 {
            return Some((y, m, d, hh, mm, ss));
        }
    }
    Some((y, m, d, 0, 0, 0))
}

fn weekday_name(y: i32, m: u32, d: u32) -> &'static str {
    // Sakamoto's algorithm (0 = Sun .. 6 = Sat).
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y_adj = if m < 3 { y - 1 } else { y };
    let idx = (y_adj + y_adj / 4 - y_adj / 100 + y_adj / 400 + T[(m - 1) as usize] + d as i32)
        .rem_euclid(7);
    match idx {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

fn month_name(m: u32) -> &'static str {
    match m {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

fn format_rfc2822(raw: &str) -> String {
    if let Some((y, m, d, hh, mm, ss)) = parse_iso_date_parts(raw) {
        format!(
            "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
            weekday_name(y, m, d),
            d,
            month_name(m),
            y,
            hh,
            mm,
            ss
        )
    } else {
        "Thu, 01 Jan 1970 00:00:00 +0000".to_string()
    }
}

fn format_rfc3339(raw: &str) -> String {
    if let Some((y, m, d, hh, mm, ss)) = parse_iso_date_parts(raw) {
        format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
    } else {
        "1970-01-01T00:00:00Z".to_string()
    }
}

fn render_rss_feed(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    rss_path: &str,
    posts: &[BlogPost<'_>],
) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let channel_link = format!("{base}{}", normalize_route(list_path));
    let self_link = format!("{base}/{rss_path}");
    let desc = col
        .description
        .as_deref()
        .or(doc.seo.default_description.as_deref())
        .unwrap_or(&doc.name);
    let last_build = posts
        .first()
        .and_then(|p| p.updated_at.as_deref().or(p.published_at.as_deref()))
        .map(format_rfc2822)
        .unwrap_or_else(|| "Thu, 01 Jan 1970 00:00:00 +0000".to_string());

    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\">\n");
    out.push_str("<channel>\n");
    let _ = writeln!(out, "  <title>{} — {}</title>", esc_html(&col.name), esc_html(&doc.name));
    let _ = writeln!(out, "  <link>{}</link>", esc_html(&channel_link));
    let _ = writeln!(out, "  <description>{}</description>", esc_html(desc));
    let _ = writeln!(out, "  <language>{}</language>", esc_html(&doc.locale));
    let _ = writeln!(out, "  <lastBuildDate>{last_build}</lastBuildDate>");
    let _ = writeln!(
        out,
        "  <atom:link href=\"{}\" rel=\"self\" type=\"application/rss+xml\"/>",
        esc_html(&self_link)
    );

    for post in posts.iter().take(25) {
        let item_link = format!("{base}{}", post.url);
        out.push_str("  <item>\n");
        let _ = writeln!(out, "    <title>{}</title>", esc_html(&post.item.title));
        let _ = writeln!(out, "    <link>{}</link>", esc_html(&item_link));
        let _ = writeln!(out, "    <guid isPermaLink=\"true\">{}</guid>", esc_html(&item_link));
        if let Some(date) = post.published_at.as_deref() {
            let _ = writeln!(out, "    <pubDate>{}</pubDate>", format_rfc2822(date));
        }
        if let Some(summary) = post
            .item
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = writeln!(out, "    <description>{}</description>", esc_html(summary));
        }
        for cat in &post.categories {
            let _ = writeln!(out, "    <category>{}</category>", esc_html(&cat.name));
        }
        out.push_str("  </item>\n");
    }

    out.push_str("</channel>\n");
    out.push_str("</rss>\n");
    out
}

fn render_atom_feed(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    atom_path: &str,
    posts: &[BlogPost<'_>],
) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let alt_link = format!("{base}{}", normalize_route(list_path));
    let self_link = format!("{base}/{atom_path}");
    let updated = posts
        .first()
        .and_then(|p| p.updated_at.as_deref().or(p.published_at.as_deref()))
        .map(format_rfc3339)
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());

    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\">\n");
    let _ = writeln!(out, "  <title>{} — {}</title>", esc_html(&col.name), esc_html(&doc.name));
    let _ = writeln!(out, "  <id>{}</id>", esc_html(&self_link));
    let _ = writeln!(out, "  <updated>{updated}</updated>");
    let _ = writeln!(out, "  <link href=\"{}\" rel=\"alternate\"/>", esc_html(&alt_link));
    let _ = writeln!(out, "  <link href=\"{}\" rel=\"self\"/>", esc_html(&self_link));

    for post in posts.iter().take(25) {
        let entry_link = format!("{base}{}", post.url);
        let entry_updated = post
            .updated_at
            .as_deref()
            .or(post.published_at.as_deref())
            .map(format_rfc3339)
            .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
        out.push_str("  <entry>\n");
        let _ = writeln!(out, "    <title>{}</title>", esc_html(&post.item.title));
        let _ = writeln!(out, "    <id>{}</id>", esc_html(&entry_link));
        let _ = writeln!(out, "    <link href=\"{}\"/>", esc_html(&entry_link));
        let _ = writeln!(out, "    <updated>{entry_updated}</updated>");
        if let Some(pub_at) = post.published_at.as_deref() {
            let _ = writeln!(out, "    <published>{}</published>", format_rfc3339(pub_at));
        }
        if let Some(author) = &post.author {
            let _ = writeln!(
                out,
                "    <author><name>{}</name></author>",
                esc_html(&author.name)
            );
        }
        if let Some(summary) = post
            .item
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = writeln!(out, "    <summary>{}</summary>", esc_html(summary));
        }
        for cat in &post.categories {
            let _ = writeln!(
                out,
                "    <category term=\"{}\" label=\"{}\"/>",
                esc_html(&cat.slug),
                esc_html(&cat.name)
            );
        }
        out.push_str("  </entry>\n");
    }

    out.push_str("</feed>\n");
    out
}

/// Alternate feed links `(title, href, mime)` for `<head>` discovery.
#[must_use]
pub(crate) fn blog_feed_links_for_doc(doc: &SiteDocument) -> Vec<(String, String, &'static str)> {
    let mut out = Vec::new();
    for col in &doc.collections {
        if col.kind != CollectionKind::Blog {
            continue;
        }
        let Some(routing) = &col.routing else {
            continue;
        };
        let blog_cfg = col.blog.as_ref().cloned().unwrap_or_default();
        let rss_path = default_feed_path(&routing.list_path, blog_cfg.rss_path.as_deref(), "rss.xml");
        let atom_path =
            default_feed_path(&routing.list_path, blog_cfg.atom_path.as_deref(), "atom.xml");
        out.push((
            format!("{} RSS Feed", col.name),
            format!("/{rss_path}"),
            "application/rss+xml",
        ));
        out.push((
            format!("{} Atom Feed", col.name),
            format!("/{atom_path}"),
            "application/atom+xml",
        ));
    }
    out
}

/// Return all taxonomy archive routes for [`CollectionKind::Blog`] collections
/// (for sitemap and internal link checking).
#[must_use]
pub(crate) fn planned_blog_taxonomy_routes(doc: &SiteDocument) -> Vec<String> {
    let mut routes = Vec::new();
    for col in &doc.collections {
        if col.kind != CollectionKind::Blog {
            continue;
        }
        let Some(routing) = &col.routing else {
            continue;
        };
        let blog_cfg = col.blog.as_ref().cloned().unwrap_or_default();
        let posts = collect_posts(col, routing, &blog_cfg);
        let mut seen = BTreeMap::new();
        for p in &posts {
            for t in &p.tags {
                seen.entry(t.url.clone()).or_insert(());
            }
            for c in &p.categories {
                seen.entry(c.url.clone()).or_insert(());
            }
            if let Some(a) = &p.author {
                seen.entry(a.url.clone()).or_insert(());
            }
        }
        routes.extend(seen.into_keys());
    }
    routes
}

/// Plan paginated blog index, post detail, tag, category, author pages, and RSS/Atom feeds.
pub(crate) fn plan_blog_collection(
    doc: &SiteDocument,
    c_idx: usize,
    col: &CollectionDef,
    routing: &CollectionRouting,
    register_route: &mut impl FnMut(&str, &str) -> bool,
) -> (Vec<PlannedCollectionPage>, BTreeMap<String, String>) {
    let mut planned = Vec::new();
    let mut feeds = BTreeMap::new();
    let blog_cfg = col.blog.as_ref().cloned().unwrap_or_default();
    let posts = collect_posts(col, routing, &blog_cfg);

    let rss_path = default_feed_path(&routing.list_path, blog_cfg.rss_path.as_deref(), "rss.xml");
    let atom_path = default_feed_path(&routing.list_path, blog_cfg.atom_path.as_deref(), "atom.xml");
    let rss_url = format!("/{rss_path}");
    let atom_url = format!("/{atom_path}");

    feeds.insert(
        rss_path.clone(),
        render_rss_feed(doc, col, &routing.list_path, &rss_path, &posts),
    );
    feeds.insert(
        atom_path.clone(),
        render_atom_feed(doc, col, &routing.list_path, &atom_path, &posts),
    );

    let page_size = usize::try_from(routing.page_size.max(1)).unwrap_or(10);
    let total_pages = posts.len().div_ceil(page_size).max(1);

    // 1. Paginated blog index
    for page_num in 1..=total_pages {
        let route = paginated_route(&routing.list_path, page_num);
        let diag_path = format!("collections[{c_idx}].routing.list_path");
        if !register_route(&route, &diag_path) {
            continue;
        }
        let start = (page_num - 1) * page_size;
        let end = (start + page_size).min(posts.len());
        let page_posts = if start < posts.len() {
            &posts[start..end]
        } else {
            &[][..]
        };
        let title = if page_num > 1 {
            format!("{} — Page {page_num}", col.name)
        } else {
            col.name.clone()
        };
        let body = if let Some(comp_name) = &routing.list_component
            && let Some(comp) = doc.components.get(comp_name)
        {
            comp.template.clone()
        } else {
            build_blog_list_nodes(
                doc,
                col,
                &BlogListContext {
                    list_path: &routing.list_path,
                    rss_url: &rss_url,
                    atom_url: &atom_url,
                    page_num,
                    total_pages,
                },
                page_posts,
            )
        };
        let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("collection-{}-page-{page_num}", col.id),
                route: RoutePattern::Static { path: route },
                title,
                description: col.description.clone(),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    // 2. Post detail pages + collect taxonomy buckets
    let mut tags_map: BTreeMap<String, (TaxonomyRef, Vec<&BlogPost<'_>>)> = BTreeMap::new();
    let mut cats_map: BTreeMap<String, (TaxonomyRef, Vec<&BlogPost<'_>>)> = BTreeMap::new();
    let mut authors_map: BTreeMap<String, (TaxonomyRef, Vec<&BlogPost<'_>>)> = BTreeMap::new();

    for (i_idx, post) in posts.iter().enumerate() {
        let diag_path = format!("collections[{c_idx}].items[{i_idx}]");
        if register_route(&post.url, &diag_path) {
            let mut body = if let Some(comp_name) = &routing.detail_component
                && let Some(comp) = doc.components.get(comp_name)
            {
                comp.template.clone()
            } else {
                build_blog_detail_nodes(doc, col, &routing.list_path, post)
            };
            let mut scripts = Vec::new();
            if blog_cfg.comments_enabled {
                let c_node = build_comments_section(&post.item.slug, &post.url);
                let mut appended = false;
                for node in &mut body {
                    if let Node::Element { tag, children, .. } = node
                        && tag.eq_ignore_ascii_case("main")
                    {
                        children.push(c_node.clone());
                        appended = true;
                        break;
                    }
                }
                if !appended {
                    body.push(c_node);
                }
                scripts.push(sws_ir::ScriptRef {
                    src: COMMENTS_JS_SRC.to_string(),
                    async_load: false,
                    defer: true,
                });
                scripts.push(sws_ir::ScriptRef {
                    src: crate::forms::TURNSTILE_SCRIPT_SRC.to_string(),
                    async_load: true,
                    defer: true,
                });
            }
            let expanded = expand_page_body_with_scope(doc, &post.url, &body, BTreeMap::new());
            planned.push(PlannedCollectionPage {
                page: Page {
                    id: format!("collection-{}-{}", col.id, post.item.slug),
                    route: RoutePattern::Static {
                        path: post.url.clone(),
                    },
                    title: post.item.title.clone(),
                    description: post.item.summary.clone().or_else(|| col.description.clone()),
                    canonical: None,
                    noindex: false,
                    is_not_found: false,
                    open_graph: None,
                    json_ld: vec![build_article_json_ld(doc, post)],
                    scripts,
                    body,
                    translations: BTreeMap::new(),
                },
                expanded,
                diag_path: diag_path.clone(),
            });
        }

        for t in &post.tags {
            tags_map
                .entry(t.slug.clone())
                .or_insert_with(|| (t.clone(), Vec::new()))
                .1
                .push(post);
        }
        for c in &post.categories {
            cats_map
                .entry(c.slug.clone())
                .or_insert_with(|| (c.clone(), Vec::new()))
                .1
                .push(post);
        }
        if let Some(a) = &post.author {
            authors_map
                .entry(a.slug.clone())
                .or_insert_with(|| (a.clone(), Vec::new()))
                .1
                .push(post);
        }
    }

    // 3. Tag pages
    for (slug, (tref, tag_posts)) in tags_map {
        let diag_path = format!("collections[{c_idx}].blog.tag.{slug}");
        if !register_route(&tref.url, &diag_path) {
            continue;
        }
        let heading = format!("Tag: {}", tref.name);
        let body = build_archive_nodes(
            doc,
            col,
            &routing.list_path,
            &heading,
            Some(&format!("Posts tagged \"{}\".", tref.name)),
            None,
            &tag_posts,
        );
        let expanded = expand_page_body_with_scope(doc, &tref.url, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("blog-{}-tag-{slug}", col.id),
                route: RoutePattern::Static { path: tref.url },
                title: heading,
                description: Some(format!("Posts tagged {}.", tref.name)),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    // 4. Category pages
    for (slug, (cref, cat_posts)) in cats_map {
        let diag_path = format!("collections[{c_idx}].blog.category.{slug}");
        if !register_route(&cref.url, &diag_path) {
            continue;
        }
        let heading = format!("Category: {}", cref.name);
        let body = build_archive_nodes(
            doc,
            col,
            &routing.list_path,
            &heading,
            Some(&format!("Posts in category \"{}\".", cref.name)),
            None,
            &cat_posts,
        );
        let expanded = expand_page_body_with_scope(doc, &cref.url, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("blog-{}-category-{slug}", col.id),
                route: RoutePattern::Static { path: cref.url },
                title: heading,
                description: Some(format!("Posts in category {}.", cref.name)),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    // 5. Author pages
    for (slug, (aref, author_posts)) in authors_map {
        let diag_path = format!("collections[{c_idx}].blog.author.{slug}");
        if !register_route(&aref.url, &diag_path) {
            continue;
        }
        let profile = blog_cfg.authors.get(&slug);
        let heading = format!("Author: {}", aref.name);
        let body = build_archive_nodes(
            doc,
            col,
            &routing.list_path,
            &heading,
            Some(&format!("Posts by {}.", aref.name)),
            profile,
            &author_posts,
        );
        let expanded = expand_page_body_with_scope(doc, &aref.url, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("blog-{}-author-{slug}", col.id),
                route: RoutePattern::Static { path: aref.url },
                title: heading,
                description: Some(format!("Posts by {}.", aref.name)),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    (planned, feeds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{
        CollectionFieldKind, CollectionFieldSchema, ContrastPair, DesignTokens, FontTokens,
    };

    fn sample_blog_doc() -> SiteDocument {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "blog-demo".to_string(),
            name: "Hearth Journal".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://hearthstone.example".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("bg".to_string(), "#E9E2D2".to_string()),
                    ("text".to_string(), "#241207".to_string()),
                ]),
                fonts: FontTokens::default(),
                spacing: BTreeMap::new(),
                radii: BTreeMap::new(),
                contrast_pairs: vec![ContrastPair {
                    foreground: "text".to_string(),
                    background: "bg".to_string(),
                    min_ratio: 4.5,
                    usage: Some("body".to_string()),
                }],
            },
            pages: vec![Page {
                id: "home".to_string(),
                route: RoutePattern::Static {
                    path: "/".to_string(),
                },
                title: "Home".to_string(),
                description: Some("Home page".to_string()),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: vec![
                    elem(
                        "a",
                        BTreeMap::from([("href".to_string(), "#main".to_string())]),
                        vec!["skip-link"],
                        vec![text("Skip to main content")],
                    ),
                    elem(
                        "header",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem(
                            "nav",
                            BTreeMap::from([("aria-label".to_string(), "Primary".to_string())]),
                            Vec::new(),
                            vec![elem(
                                "a",
                                BTreeMap::from([("href".to_string(), "/blog".to_string())]),
                                Vec::new(),
                                vec![text("Journal")],
                            )],
                        )],
                    ),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Welcome")])],
                    ),
                    elem(
                        "footer",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Demo")])],
                    ),
                ],
                translations: BTreeMap::new(),
            }],
            ..SiteDocument::default()
        };

        doc.collections.push(CollectionDef {
            uid: Some("col.blog".to_string()),
            id: "blog".to_string(),
            name: "Journal".to_string(),
            kind: CollectionKind::Blog,
            description: Some("Seasonal notes and recipes.".to_string()),
            fields: vec![
                CollectionFieldSchema {
                    name: "author".to_string(),
                    label: "Author".to_string(),
                    kind: CollectionFieldKind::Text,
                    required: true,
                    default_value: None,
                    description: None,
                },
                CollectionFieldSchema {
                    name: "published_at".to_string(),
                    label: "Published".to_string(),
                    kind: CollectionFieldKind::Date,
                    required: false,
                    default_value: None,
                    description: None,
                },
                CollectionFieldSchema {
                    name: "tags".to_string(),
                    label: "Tags".to_string(),
                    kind: CollectionFieldKind::StringList,
                    required: false,
                    default_value: None,
                    description: None,
                },
                CollectionFieldSchema {
                    name: "categories".to_string(),
                    label: "Categories".to_string(),
                    kind: CollectionFieldKind::StringList,
                    required: false,
                    default_value: None,
                    description: None,
                },
                CollectionFieldSchema {
                    name: "body".to_string(),
                    label: "Body".to_string(),
                    kind: CollectionFieldKind::RichText,
                    required: false,
                    default_value: None,
                    description: None,
                },
            ],
            routing: Some(CollectionRouting {
                list_path: "/blog".to_string(),
                detail_pattern: "/blog/{slug}".to_string(),
                page_size: 10,
                list_component: None,
                detail_component: None,
            }),
            blog: Some(BlogConfig {
                authors: BTreeMap::from([(
                    "alex-mercer".to_string(),
                    BlogAuthor {
                        name: "Alex Mercer".to_string(),
                        bio: Some("Head baker & roaster.".to_string()),
                        url: Some("https://hearthstone.example/about".to_string()),
                    },
                )]),
                ..BlogConfig::default()
            }),
            items: vec![
                CollectionItem {
                    uid: Some("col.blog.1".to_string()),
                    slug: "autumn-roast".to_string(),
                    title: "Autumn Roast & Rye".to_string(),
                    summary: Some("Notes on our seasonal single-origin roast.".to_string()),
                    draft: false,
                    fields: BTreeMap::from([
                        ("author".to_string(), json!("Alex Mercer")),
                        ("published_at".to_string(), json!("2026-10-15T09:00:00Z")),
                        ("categories".to_string(), json!(["Coffee"])),
                        ("tags".to_string(), json!(["Roasting", "Autumn"])),
                        (
                            "body".to_string(),
                            json!("First paragraph.\n\nSecond paragraph with <xml> & chars."),
                        ),
                    ]),
                },
                CollectionItem {
                    uid: Some("col.blog.2".to_string()),
                    slug: "draft-notes".to_string(),
                    title: "Secret Draft".to_string(),
                    summary: None,
                    draft: true,
                    fields: BTreeMap::from([("author".to_string(), json!("Alex Mercer"))]),
                },
            ],
        });
        doc
    }

    #[test]
    fn compiles_blog_pages_taxonomies_article_jsonld_and_rss_atom() {
        let doc = sample_blog_doc();
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");

        for expected in [
            "blog/index.html",
            "blog/autumn-roast/index.html",
            "blog/tag/roasting/index.html",
            "blog/tag/autumn/index.html",
            "blog/category/coffee/index.html",
            "blog/author/alex-mercer/index.html",
            "blog/rss.xml",
            "blog/atom.xml",
        ] {
            assert!(compiled.files.contains_key(expected), "missing {expected}");
        }
        assert!(!compiled.files.contains_key("blog/draft-notes/index.html"));

        let post_html = &compiled.files["blog/autumn-roast/index.html"];
        assert!(post_html.contains("<h1>Autumn Roast &amp; Rye</h1>"));
        assert!(post_html.contains("\"@type\":\"Article\"") || post_html.contains("\"@type\": \"Article\""));
        assert!(post_html.contains("2026-10-15T09:00:00Z"));
        assert!(post_html.contains("Head baker") || compiled.files["blog/author/alex-mercer/index.html"].contains("Head baker"));

        let rss = &compiled.files["blog/rss.xml"];
        assert!(rss.contains("<rss version=\"2.0\""));
        assert!(rss.contains("<title>Autumn Roast &amp;amp; Rye</title>") || rss.contains("Autumn Roast"));
        assert!(rss.contains("<pubDate>Thu, 15 Oct 2026 09:00:00 +0000</pubDate>"));
        assert!(!rss.contains("Secret Draft"));

        let atom = &compiled.files["blog/atom.xml"];
        assert!(atom.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\">"));
        assert!(atom.contains("<published>2026-10-15T09:00:00Z</published>"));
        assert!(atom.contains("<author><name>Alex Mercer</name></author>"));
        assert!(!atom.contains("Secret Draft"));

        let home_html = &compiled.files["index.html"];
        assert!(home_html.contains("application/rss+xml"));
        assert!(home_html.contains("application/atom+xml"));
    }
}
