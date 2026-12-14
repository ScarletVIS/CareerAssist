const words = {
  ru: {title:"Поделиться вакансиями", back:"К каталогу", empty:"В локальной коллекции пока нет вакансий.", all:"Выбрать все доступные", none:"Снять выбор", publish:"Опубликовать выбранные", pending:"Результат прошлой отправки неизвестен. Сначала проверьте каталог.", linked:"Уже в каталоге", ready:"Готова к публикации", sent:"Опубликована", error:"Ошибка", verify:"Связать с существующей вакансией", remote:"ID вакансии на сайте", retry:"Я проверил каталог и хочу повторить отправку", audience:"Публикации видны пользователям общей базы. JobAssist может запустить анализ текста. Общие вакансии нельзя изменить или удалить через desktop.", chosen:"Выбрано", finished:"Обработка завершена", description:"Описание для публикации", stop:"Остановить после текущей", failed:"Ошибок", ok:"Подтверждено"},
  en: {title:"Share vacancies",back:"Back to catalog",empty:"Your local vacancy collection is empty.",all:"Select all eligible",none:"Clear selection",publish:"Publish selected",pending:"The last request has an unknown outcome. Check the catalog first.",linked:"Already in catalog",ready:"Ready to publish",sent:"Published",error:"Error",verify:"Link to existing vacancy",remote:"Vacancy ID on site",retry:"I checked the catalog and want to retry",audience:"Shared vacancies are visible to users of this site. JobAssist may analyze their text. Desktop cannot edit or delete a shared vacancy.",chosen:"Selected",finished:"Finished",description:"Description to publish",stop:"Stop after this item",failed:"Failed",ok:"Confirmed"}
};
function el(tag,text) {const n=document.createElement(tag); if(text!=null)n.textContent=text;return n;}
function btn(text,click){const n=el("button",text);n.type="button";n.onclick=click;return n;}
function label(text,input){const l=el("label");l.append(input,document.createTextNode(" "+text));return l;}
export async function renderPublication({site,token,lang,invoke,content,isCurrent,back}) {
  const t=words[lang]??words.ru;
  const section=el("section");
  section.className="publication-panel";
  content.replaceChildren(section);
  const active=()=>isCurrent() && section.isConnected;
  let busy=false,stopped=false;
  const goBack=btn(t.back,()=>{stopped=true;back();});
  const heading=el("div");
  heading.className="catalog-connection";
  goBack.className="section-back";
  heading.append(el("h2",t.title),goBack);
  const destination=el("p",site);
  destination.className="page-context";
  section.append(heading,destination);
  const rows=await invoke("publication_preview",{site});
  if(!active())return;
  const status=el("p");status.setAttribute("role","status");
  const items=[];
  const list=el("div"),controls=el("div");
  list.className="import-cards";
  controls.className="actions";
  const publish=btn(t.publish,async()=>{
    if(busy)return;
    const chosen=items.filter(row=>row.pick.checked&&!row.pick.disabled);
    if(!chosen.length)return;
    busy=true;stopped=false;
    controls.inert=true;list.inert=true;stop.hidden=false;
    let ok=0,errors=0;
    try{
      for(const row of chosen){
        if(stopped||!active())break;
        try{
          const remoteId=await invoke("publish_vacancy",{site,token,item:row.item(),retry:row.retry.checked});
          row.markLinked(remoteId);ok++;
        }catch(e){
          const reason=e instanceof Error ? e.message : String(e);
          const [ru,en]=reason.split(" / ");
          row.note.textContent=(lang==="en"&&en) ? en : ru;
          if (/^(Сайт мог сохранить вакансию\.|The site may have saved)/u.test(reason)) {
            row.configureRecovery(true);
          } else if (/^(Сайт обнаружил дубликат\.|The site found a duplicate)/u.test(reason)) {
            row.configureRecovery(false);
          }
          errors++;
        }
        status.textContent=t.ok+": "+ok+" · "+t.failed+": "+errors;
      }
      status.textContent=t.finished+" · "+t.ok+": "+ok+" · "+t.failed+": "+errors;
    }finally{busy=false;controls.inert=false;list.inert=false;stop.hidden=true;update();}
  });
  const stop=btn(t.stop,()=>{stopped=true;});stop.hidden=true;
  publish.className="primary";
  function update(){const n=items.filter(r=>r.pick.checked&&!r.pick.disabled).length;publish.textContent=t.publish+" ("+n+")";publish.disabled=n===0||busy;}
  controls.append(btn(t.all,()=>{for(const r of items)if(!r.pick.disabled)r.pick.checked=true;update();}),btn(t.none,()=>{for(const r of items)r.pick.checked=false;update();}),publish);
  section.append(el("p",t.audience),controls,stop,status,list);
  if(!rows.length){const empty=el("p",t.empty);empty.className="empty";list.append(empty);}
  for(const row of rows){
    const card=el("article");card.className="card publication-entry";
    const pick=el("input");pick.type="checkbox";pick.onchange=update;
    const note=el("p"), detail=el("details"), description=el("textarea");description.setAttribute("aria-label", t.description+" · "+row.title);description.value=row.description;description.rows=4;
    const summary=el("summary",t.description);
    detail.append(summary,description);
    if(row.url)detail.append(el("p",row.url));
    const retry=el("input");retry.type="checkbox";
    const retryLabel=label(t.retry,retry);
    const recovery=el("div"),remote=el("input");remote.type="number";remote.min="1";remote.setAttribute("aria-label",t.remote);remote.placeholder=t.remote;
    const item=()=>({id:row.id,title:row.title,company:row.company,description:description.value,url:row.url??null});
    function markLinked(id){note.textContent=t.linked+" #"+id;pick.checked=false;pick.disabled=true;description.readOnly=true;recovery.hidden=true;}
    function configureRecovery(uncertain){
      recovery.hidden=false;
      retryLabel.hidden=!uncertain;
      retry.checked=false;
      pick.checked=false;
      pick.disabled=uncertain;
      update();
    }
    retry.onchange=()=>{pick.disabled=!retry.checked;pick.checked=retry.checked;update();};
    const link=btn(t.verify,async()=>{
      const id=Number(remote.value);if(busy||!Number.isSafeInteger(id)||id<1){remote.focus();return;}
      link.disabled=true;
      try{markLinked(await invoke("resolve_publication",{site,token,item:item(),remoteId:id}));}catch(e){note.textContent=String(e);}finally{link.disabled=false;update();}
    });
    recovery.className="publication-recovery";
    const remoteLabel=el("label",t.remote);
    remoteLabel.append(remote);
    recovery.append(retryLabel,remoteLabel,link);
    card.append(label([row.title,row.company].filter(Boolean).join(" · "),pick),detail,note,recovery);list.append(card);
    items.push({pick,retry,item,markLinked,configureRecovery,note});
    recovery.hidden=true;note.textContent=t.ready;
    if(row.remoteId!=null)markLinked(row.remoteId);
    else if(row.pending){note.textContent=t.pending;configureRecovery(true);}
  }
  update();
}
