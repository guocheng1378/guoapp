// 测试用 drpy 源脚本：目录/搜索/详情/播放全部走 req + pdfh/pdfa/pd，
// 页面结构对应 provider_drpy_test.go 里的测试服务器响应。
// 相对地址由宿主按站点根补全（req/pd 内置该语义）。

function home(filter) {
    var html = req('/index.html').content;
    var items = pdfa(html, 'body&&.nav&&a');
    var classes = [];
    for (var i = 0; i < items.length; i++) {
        classes.push({
            type_id: pdfh(items[i], 'a&&data-id'),
            type_name: pdfh(items[i], 'a&&text')
        });
    }
    return { class: classes };
}

function category(tid, pg, filter, extend) {
    var html = req('/list-' + tid + '-' + pg + '.html').content;
    var items = pdfa(html, 'body&&.item');
    var list = [];
    for (var i = 0; i < items.length; i++) {
        list.push({
            vod_id: pdfh(items[i], 'a&&href'),
            vod_name: pdfh(items[i], 'a&&title'),
            vod_pic: pd(items[i], 'img&&src'),
            vod_remarks: pdfh(items[i], '.remark&&text')
        });
    }
    return { list: list, pagecount: 3 };
}

function search(wd, quick, pg) {
    var html = req('/search?wd=' + urlencode(wd)).content;
    var items = pdfa(html, 'body&&.item');
    var list = [];
    for (var i = 0; i < items.length; i++) {
        list.push({
            vod_id: pdfh(items[i], 'a&&href'),
            vod_name: pdfh(items[i], 'a&&title'),
            vod_pic: pd(items[i], 'img&&src'),
            vod_remarks: pdfh(items[i], '.remark&&text')
        });
    }
    return { list: list };
}

function detail(ids) {
    var html = req(ids).content;
    return {
        list: [{
            vod_id: ids,
            vod_name: pdfh(html, 'h1&&text'),
            vod_pic: pd(html, '.poster&&img&&src'),
            vod_content: pdfh(html, '.intro&&text'),
            vod_play_from: '测试线路$$$备用线路',
            vod_play_url: pdfh(html, '.play-data&&text')
        }]
    };
}

function play(flag, id, flags) {
    return { parse: 0, url: id, header: { Referer: BASE + '/' } };
}
